//! The views of the connection: what the user wants to see, and what runs for
//! it on the host. The wish outlasts a pause and a lost connection, a run does
//! not: every start has a new generation, and whatever belongs to an older one
//! is dropped, however late it comes (see `ViewKey`).
//!
//! A session without views, with a host that does not know them, has Desktop
//! alone, which is there from its start to its end.
//!
//! The state is behind one lock, under which everything about it is sent too, so
//! that the host hears of changes in the order they happened. Taken after the
//! lock of `standby`, and before those of a view.

mod datagrams;
mod desktop;
mod focus;
mod gate;
mod life;
mod list;
mod messages;
mod status;
mod streams;
mod window;
mod windows;

pub use desktop::Desktop;
pub use list::{Listing, WindowList};
pub(super) use messages::Configs;
pub use windows::{NotOpened, OpenWindow, RemoteWindow, Suspension, WindowEnd, WindowNews, MAX_OPEN_WINDOWS};

use super::outbox::{Outbox, Way};
use super::view::{Ceiling, View};
use super::{Link, Ui};
use desktop::DesktopWish;
use focus::Focus;
use list::List;
use macremote_proto::{InputEvent, Message, Source, StartView, ViewKey, DESKTOP};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use window::Window;

/// What the connection can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Session {
    /// There is none.
    #[default]
    None,
    /// The host knows no views: it shows Desktop, always, and no windows.
    DesktopOnly,
    Views,
}

#[derive(Default)]
pub(super) struct Shared(Mutex<State>);

#[derive(Default)]
struct State {
    session: Session,
    /// To a host with views, while it may have some: not during a pause.
    way: Option<Way>,
    desktop: DesktopWish,
    windows: BTreeMap<u16, Window>,
    /// The number of the last window opened over this connection.
    last_window: u16,
    /// Counts the windows opened over any connection.
    opened: u64,
    /// Of any view over any connection, so that none has had the next one.
    last_generation: u32,
    focus: Focus,
    /// What the host was told last.
    focus_sent: Option<ViewKey>,
    list: List,
    /// Counts starts and stops, for the receiving threads.
    changes: u64,
}

/// A view from one start to its stop.
struct Run {
    key: ViewKey,
    view: Arc<View>,
    /// For what is said about it. Closed with the stop.
    line: Arc<Outbox>,
    /// The host has said that it runs.
    started: bool,
    since: Instant,
}

/// What a receiving thread knows of the views that run.
#[derive(Default)]
struct Running {
    changes: u64,
    views: BTreeMap<ViewKey, Receiving>,
}

#[derive(Clone)]
struct Receiving {
    view: Arc<View>,
    line: Arc<Outbox>,
    started: bool,
}

impl Link {
    fn views(&self) -> MutexGuard<'_, State> {
        self.views.0.lock().unwrap()
    }

    pub fn session(&self) -> Session {
        self.views().session
    }

    /// Whether the host is to show Desktop now, on a connection with views.
    pub(super) fn desktop_runs(&self) -> bool {
        self.views().desktop.run.is_some()
    }

    /// Input for Desktop. Goes only while Desktop has the focus, unless the
    /// host knows nothing else anyway.
    pub fn desktop_input(&self, event: InputEvent) {
        let state = self.views();
        if state.session != Session::Views {
            drop(state);
            return self.send(&Message::Input(event));
        }
        let focused = state.desktop.run.as_ref().filter(|run| state.focus_sent == Some(run.key));
        if let Some(run) = focused {
            run.line.send(&Message::Input(event));
        }
    }

    /// Nothing while Desktop does not run: it is said with the next start.
    pub(super) fn send_about_desktop(&self, message: &Message) {
        let state = self.views();
        match &state.desktop.run {
            Some(run) => run.line.send(message),
            None if state.session != Session::Views => self.send(message),
            None => {}
        }
    }

    /// Whether the window that shows Desktop has the keyboard.
    pub fn set_desktop_focused(&self, focused: bool) {
        self.views().set_focused(DESKTOP, focused);
    }

    /// The video that is wanted now, if it changed since the thread looked last.
    fn look_at_views(&self, running: &mut Running) -> bool {
        let state = self.views();
        if state.changes == running.changes {
            return false;
        }
        let receiving = |run: &Run| {
            let Run { view, line, started, .. } = run;
            (run.key, Receiving { view: view.clone(), line: line.clone(), started: *started })
        };
        *running = Running { changes: state.changes, views: state.runs().map(receiving).collect() };
        true
    }

    /// Asks the host for its windows. Returns at once; what it says is in
    /// `window_list`.
    pub fn list_windows(&self) {
        let mut state = self.views();
        if let Some(way) = state.way.clone() {
            let request = state.list.ask(Instant::now());
            way.send(&Message::ListWindows { request });
        }
    }

    pub fn window_list(&self) -> WindowList {
        self.views().list.shown()
    }
}

impl State {
    fn runs(&self) -> impl Iterator<Item = &Run> {
        self.desktop.run.iter().chain(self.windows.values().filter_map(|window| window.run.as_ref()))
    }

    fn run(&self, key: ViewKey) -> Option<&Run> {
        self.runs().find(|run| run.key == key)
    }

    /// `what` the user did, for the log. `before` is called with the key before
    /// the host hears of it. `None` while nothing can run.
    fn start(
        &mut self,
        view: &Arc<View>,
        number: u16,
        source: Source,
        what: &'static str,
        before: impl FnOnce(ViewKey),
    ) -> Option<Run> {
        let way = self.way.clone()?;
        self.last_generation += 1;
        let key = ViewKey { view: number, generation: self.last_generation };
        before(key);
        let line = Outbox::about(key, way.clone());
        view.start(&line, what);
        self.changes += 1;
        let Ceiling { cap, view_width, view_height } = view.ceiling();
        way.send(&Message::StartView(StartView { key, source, cap, view_width, view_height }));
        Some(Run { key, view: view.clone(), line, started: false, since: Instant::now() })
    }

    /// From here on nothing of it is shown, and nothing about it is sent.
    fn end(&mut self, run: Run) {
        run.line.close();
        run.view.stop();
        self.changes += 1;
    }

    fn set_focused(&mut self, view: u16, focused: bool) {
        match focused {
            true => self.focus.gained(view),
            false => self.focus.lost(view),
        }
        self.sync_focus();
    }

    /// Tells the host whose input counts, if that is another view now. After
    /// every change of the focus or of what runs.
    fn sync_focus(&mut self) {
        let Some(way) = self.way.clone() else { return };
        let holder = self.focus.holder();
        let now = self.runs().map(|run| run.key).find(|key| Some(key.view) == holder);
        if now == self.focus_sent {
            return;
        }
        let before = std::mem::replace(&mut self.focus_sent, now);
        if let Some(window) = before.and_then(|key| self.windows.get_mut(&key.view)) {
            window.gate.let_go();
        }
        way.send(&Message::FocusView(now));
    }
}

#[cfg(test)]
mod tests;
