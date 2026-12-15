//! Remote windows as views: opening and closing them, what their local windows
//! hear and what those send. A window's handle holds for one connection, so a
//! window ends with it. A pause or a lock of the host's screen only suspends it:
//! afterwards it is asked for again, and the host checks anew what the handle
//! stands for.

use super::window::Window;
use super::{Session, State};
use crate::display::FrameSink;
use crate::net::view::Ceiling;
use crate::net::{Link, Standby};
use macremote_proto::{
    AppIcon, MaxRes, MenuItem, MenuOutcome, Message, Name, Size, StopReason, ViewKey, WindowHandle, WindowInput,
    WindowState,
};
use std::sync::{Arc, MutexGuard};

/// The one thing that keeps this release to a single window at a time.
pub const MAX_OPEN_WINDOWS: usize = 1;

/// What a local window hears about its remote one, in this order.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowNews {
    /// The host is about to be asked for it; pictures of earlier keys are old.
    /// Comes again after every suspension.
    Starting(ViewKey),
    /// The host shows it. This is its full size in pixels.
    Started(ViewKey, Size),
    State(ViewKey, WindowState),
    Icon(AppIcon),
    /// What the window is called there now.
    Title(Name),
    /// The app's menus, in answer to `RemoteWindow::list_menus`.
    Menus(ViewKey, u32, Vec<MenuItem>),
    MenuPressed(ViewKey, u32, MenuOutcome),
    /// Its picture has to go; `Starting` follows if it comes back.
    Suspended(Suspension),
    /// Always the last.
    Ended(WindowEnd),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suspension {
    /// The host's screen is locked.
    Locked,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowEnd {
    /// `RemoteWindow::close`.
    Closed,
    /// By the host, never because of a lock.
    Stopped(StopReason),
    /// The connection was lost, or the user left the host.
    Disconnected,
}

/// Why a window was not opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotOpened {
    /// No connection, a paused one, or one to a host without views.
    NotConnected,
    Locked,
    /// `MAX_OPEN_WINDOWS` are.
    TooMany,
}

pub struct OpenWindow {
    pub handle: WindowHandle,
    /// Gets a thread of its own, so it may take its time.
    pub sink: Box<dyn FrameSink>,
    /// Called from several threads, one after the other, with the link locked:
    /// it has to return at once and must not call the link, nor the
    /// `RemoteWindow`. The first call comes before `open_window` returns.
    pub news: Box<dyn FnMut(WindowNews) + Send>,
}

/// A window of the host that is open on this Mac, for whoever shows it. Does
/// nothing once the window has ended.
#[derive(Clone)]
pub struct RemoteWindow {
    link: Arc<Link>,
    /// Its view has that for one connection; the next one starts over.
    number: u16,
    id: u64,
}

impl Link {
    /// Returns at once; how it goes is told by `OpenWindow::news`.
    pub fn open_window(self: &Arc<Self>, window: OpenWindow) -> Result<RemoteWindow, NotOpened> {
        // Until the host is back nobody knows whether its screen is locked.
        if self.standby() != Standby::Off {
            return Err(NotOpened::NotConnected);
        }
        let mut state = self.views();
        if state.session != Session::Views || state.way.is_none() || !self.connected() {
            return Err(NotOpened::NotConnected);
        }
        if self.locked() {
            return Err(NotOpened::Locked);
        }
        if state.windows.len() >= MAX_OPEN_WINDOWS {
            return Err(NotOpened::TooMany);
        }
        let number = state.last_window.checked_add(1).ok_or(NotOpened::TooMany)?;
        state.last_window = number;
        state.opened += 1;
        let id = state.opened;
        let mut window = Window::new(id, window);
        window.start(number, &mut state, "window opened");
        state.windows.insert(number, window);
        state.sync_focus();
        drop(state);
        self.tell_ui(|ui| ui.views());
        Ok(RemoteWindow { link: self.clone(), number, id })
    }

    /// How many windows are open, the suspended ones included.
    pub fn open_windows(&self) -> usize {
        self.views().windows.len()
    }
}

impl RemoteWindow {
    /// The state, unless the window has ended.
    fn state(&self) -> Option<MutexGuard<'_, State>> {
        let state = self.link.views();
        let is_open = state.windows.get(&self.number).is_some_and(|window| window.id == self.id);
        is_open.then_some(state)
    }

    /// Closes the view. The window stays open on the host.
    pub fn close(&self) {
        let Some(mut state) = self.state() else { return };
        let Some(window) = state.windows.remove(&self.number) else { return };
        let key = window.run.as_ref().map(|run| run.key);
        window.end(self.number, &mut state, WindowEnd::Closed);
        if let (Some(key), Some(way)) = (key, &state.way) {
            way.send(&Message::StopView(key));
        }
        state.sync_focus();
        drop(state);
        self.link.tell_ui(|ui| ui.window_ended(WindowEnd::Closed));
    }

    /// Whether the local window has the keyboard.
    pub fn set_focused(&self, focused: bool) {
        if let Some(mut state) = self.state() {
            state.set_focused(self.number, focused);
        }
    }

    /// Input as the local window aimed it at the picture of view `key`. Goes
    /// only while that one runs and has the focus; what was sent down always
    /// comes up again. Whether the host takes it is for the two ends, see `gate`.
    pub fn input(&self, key: ViewKey, input: WindowInput) {
        let Some(mut state) = self.state() else { return };
        let focused = state.focus_sent == Some(key);
        let Some((run, gate)) = state.window(self.number, key) else { return };
        if let Some(event) = gate.pass(input.event, focused) {
            run.line.send(&Message::WindowInput(WindowInput { geometry: input.geometry, event }));
        }
    }

    /// Asks for another size of the real window. The answer is in
    /// `WindowState::resize`.
    pub fn resize(&self, key: ViewKey, request: u32, points: Size) {
        let Some(mut state) = self.state() else { return };
        if let Some((run, _)) = state.window(self.number, key) {
            run.line.send(&Message::ResizeWindow { request, points });
        }
    }

    /// Asks for the menus of the app as they are now. The answer comes as
    /// `WindowNews::Menus`.
    pub fn list_menus(&self, key: ViewKey, request: u32) {
        let Some(mut state) = self.state() else { return };
        if let Some((run, _)) = state.window(self.number, key) {
            run.line.send(&Message::ListMenus { request });
        }
    }

    /// Chooses the item that `path` leads to in the menus last heard, which had
    /// this title. Only while the window has the focus, as for input; the
    /// answer comes as `WindowNews::MenuPressed`.
    pub fn press_menu(&self, key: ViewKey, request: u32, path: Vec<u16>, title: Name) {
        let Some(mut state) = self.state() else { return };
        let focused = state.focus_sent == Some(key);
        if let Some((run, _)) = state.window(self.number, key).filter(|_| focused) {
            run.line.send(&Message::PressMenu { request, path, title });
        }
    }

    /// How many pixels the picture covers on this Mac.
    pub fn set_covered(&self, width: u16, height: u16) {
        let Some(state) = self.state() else { return };
        let Some(window) = state.windows.get(&self.number) else { return };
        let ceiling = Ceiling { cap: MaxRes::Auto, view_width: width, view_height: height };
        if window.view.set_ceiling(ceiling) {
            if let Some(run) = &window.run {
                run.line.send(&ceiling.message());
            }
        }
    }
}
