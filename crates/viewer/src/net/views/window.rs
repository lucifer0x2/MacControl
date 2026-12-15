//! One open window: what runs for it, and what the host says about it.

use super::gate::Gate;
use super::{OpenWindow, Run, State, Suspension, WindowEnd, WindowNews};
use crate::net::view::View;
use macremote_proto::{AppIcon, Name, Size, Source, StopReason, ViewKey, WindowHandle, WindowState};
use std::sync::Arc;

pub(super) struct Window {
    /// No other window has it, not over another connection either.
    pub id: u64,
    handle: WindowHandle,
    pub view: Arc<View>,
    news: Box<dyn FnMut(WindowNews) + Send>,
    pub run: Option<Run>,
    /// Why there is no run.
    suspended: Option<Suspension>,
    pub gate: Gate,
}

impl Window {
    /// With its decoder thread, which lasts until `end`.
    pub fn new(id: u64, window: OpenWindow) -> Window {
        let OpenWindow { handle, sink, news } = window;
        let view = Arc::new(View::default());
        let decoding = view.clone();
        std::thread::Builder::new()
            .name(format!("decoder {id}"))
            .spawn(move || decoding.decode_forever(Some(sink)))
            .expect("spawn decoder thread");
        Window { id, handle, view, news, run: None, suspended: None, gate: Gate::default() }
    }

    /// If it does not run already.
    pub fn start(&mut self, number: u16, state: &mut State, what: &'static str) {
        let Window { handle, view, news, run, .. } = self;
        if run.is_none() {
            *run = state.start(view, number, Source::Window(*handle), what, |key| news(WindowNews::Starting(key)));
            self.suspended = None;
        }
    }

    fn stop(&mut self, state: &mut State) {
        self.gate.reset();
        if let Some(run) = self.run.take() {
            state.end(run);
        }
    }

    fn suspend(&mut self, state: &mut State, why: Suspension) {
        self.stop(state);
        if self.suspended.replace(why) != Some(why) {
            (self.news)(WindowNews::Suspended(why));
        }
    }

    /// It is out of `state.windows` already.
    pub fn end(mut self, number: u16, state: &mut State, why: WindowEnd) {
        self.stop(state);
        state.focus.lost(number);
        self.view.decoding.end();
        (self.news)(WindowNews::Ended(why));
    }
}

impl State {
    /// The window in this generation.
    pub fn window(&mut self, number: u16, key: ViewKey) -> Option<(&Run, &mut Gate)> {
        let window = self.windows.get_mut(&number)?;
        let run = window.run.as_ref().filter(|run| run.key == key)?;
        Some((run, &mut window.gate))
    }

    /// Does something to each window that may also change what runs.
    fn each_window(&mut self, mut work: impl FnMut(u16, &mut Window, &mut State)) {
        let mut windows = std::mem::take(&mut self.windows);
        windows.iter_mut().for_each(|(number, window)| work(*number, window, self));
        self.windows = windows;
    }

    pub(super) fn suspend_windows(&mut self, why: Suspension) {
        self.each_window(|_, window, state| window.suspend(state, why));
    }

    /// The host shows windows again, and checks by itself whether the handles
    /// still stand for the same ones.
    pub(super) fn bring_windows_back(&mut self) {
        self.each_window(|number, window, state| window.start(number, state, "window back"));
        self.sync_focus();
    }

    /// Returns whether there were any.
    pub(super) fn end_all_windows(&mut self) -> bool {
        let windows = std::mem::take(&mut self.windows);
        let any = !windows.is_empty();
        windows.into_iter().for_each(|(number, window)| window.end(number, self, WindowEnd::Disconnected));
        any
    }

    pub(super) fn window_started(&mut self, key: ViewKey, pixels: Size) {
        if let Some((run, news)) = self.listening(key) {
            run.started = true;
            news(WindowNews::Started(key, pixels));
            self.changes += 1;
        }
    }

    /// Returns why the window has ended, if it has.
    pub(super) fn window_stopped(&mut self, key: ViewKey, reason: StopReason) -> Option<WindowEnd> {
        self.listening(key)?;
        let mut window = self.windows.remove(&key.view)?;
        let end = match reason {
            StopReason::Locked => {
                window.suspend(self, Suspension::Locked);
                self.windows.insert(key.view, window);
                None
            }
            _ => {
                let end = WindowEnd::Stopped(reason);
                window.end(key.view, self, end);
                Some(end)
            }
        };
        self.sync_focus();
        end
    }

    pub(super) fn window_state(&mut self, key: ViewKey, now: WindowState) {
        if let Some((_, gate)) = self.window(key.view, key) {
            gate.describe();
        }
        if let Some((_, news)) = self.listening(key) {
            news(WindowNews::State(key, now));
        }
    }

    pub(super) fn window_icon(&mut self, key: ViewKey, icon: AppIcon) {
        if let Some((_, news)) = self.listening(key) {
            news(WindowNews::Icon(icon));
        }
    }

    pub(super) fn window_title(&mut self, key: ViewKey, title: Name) {
        self.window_news(key, WindowNews::Title(title));
    }

    /// What the host said about `key`, for whoever shows it; nothing if it is late.
    pub(super) fn window_news(&mut self, key: ViewKey, said: WindowNews) {
        if let Some((_, news)) = self.listening(key) {
            news(said);
        }
    }

    /// Who hears of what the host says about `key`; nobody if it is late.
    fn listening(&mut self, key: ViewKey) -> Option<(&mut Run, &mut (dyn FnMut(WindowNews) + Send))> {
        let window = self.windows.get_mut(&key.view)?;
        let run = window.run.as_mut().filter(|run| run.key == key)?;
        Some((run, &mut *window.news))
    }
}
