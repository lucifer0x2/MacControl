//! What becomes of the views as the connection comes and goes, is paused, or the
//! host's screen is locked.

use super::{Link, Session, Suspension, Ui};
use crate::net::outbox::{Outbox, Way};
use std::sync::Arc;
use std::time::Instant;

impl Link {
    /// A connection without views is there. False if the user wants none
    /// without Desktop, or by now none at all, and then it must not be used.
    /// From here on Desktop cannot be switched off.
    pub(in crate::net) fn accept_desktop_only(&self, still_wanted: impl FnOnce() -> bool) -> bool {
        let mut state = self.views();
        // Under the lock: whoever leaves the host after this resets the session.
        let accepted = state.desktop.wanted && still_wanted();
        if accepted {
            state.session = Session::DesktopOnly;
        }
        accepted
    }

    /// The connection is there, and `way` leads to its host.
    pub(in crate::net) fn views_connected(&self, way: Way, outbox: &Arc<Outbox>, has_views: bool) {
        let mut state = self.views();
        (state.last_window, state.focus_sent) = (0, None);
        if has_views {
            (state.session, state.way) = (Session::Views, Some(way));
            state.start_desktop(&self.desktop, "connected");
            state.sync_focus();
        } else {
            state.session = Session::DesktopOnly;
            self.desktop.decoding.open(outbox);
        }
    }

    /// The user takes a break: no view runs, and nothing about any is sent.
    pub(in crate::net) fn views_paused(&self) {
        let mut state = self.views();
        if state.session != Session::Views {
            return self.desktop.decoding.pause();
        }
        if let Some(run) = state.desktop.run.take() {
            state.end(run);
        }
        state.suspend_windows(Suspension::Paused);
        state.list.clear(false);
        (state.way, state.focus_sent) = (None, None);
    }

    /// The host was asked to go on, over `way`. Windows wait until it has said
    /// that its screen is not locked.
    pub(in crate::net) fn views_resumed(&self, way: Way) {
        let mut state = self.views();
        state.way = Some(way);
        state.start_desktop(&self.desktop, "resumed");
        state.sync_focus();
    }

    /// The host said whether its screen is locked: just now, or that it is as it
    /// was. A window is asked for again each time it says it is not, so also
    /// when the host stopped the window and says nothing more of the lock.
    /// Returns whether the window list is another one now.
    pub(in crate::net) fn views_locked(&self, locked: bool) -> bool {
        let mut state = self.views();
        if state.way.is_none() {
            return false;
        }
        let before = state.list.shown();
        if locked {
            state.suspend_windows(Suspension::Locked);
            state.list.clear(true);
            state.sync_focus();
        } else {
            state.bring_windows_back();
            state.list.unlocked();
        }
        state.list.shown() != before
    }

    /// The connection is over. Desktop's last picture stays for the next one.
    /// Returns whether windows ended with it.
    pub(in crate::net) fn views_disconnected(&self) -> bool {
        let mut state = self.views();
        let state = &mut *state;
        (state.session, state.way, state.focus_sent) = (Session::None, None, None);
        if let Some(run) = state.desktop.run.take() {
            run.line.close();
            state.changes += 1;
            self.desktop.decoding.close();
        }
        state.desktop.trouble = None;
        state.list.clear(false);
        state.end_all_windows()
    }

    /// For the ticker.
    pub(in crate::net) fn views_tick(&self, ui: &dyn Ui) {
        let mut state = self.views();
        if state.way.is_none() {
            return;
        }
        let now = Instant::now();
        let changed = state.list.tick(now) | state.retry_desktop(&self.desktop, now);
        drop(state);
        if changed {
            self.clipboard_follows();
            ui.views();
        }
    }
}
