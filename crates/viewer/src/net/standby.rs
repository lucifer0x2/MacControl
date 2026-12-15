//! Standby: the connection stays while the user takes a break, and nothing
//! else does. The outbox is closed, so whatever waits to be sent is lost; the
//! host stops its video, and what it sent before is told from what comes after
//! by the counts in its answer. `Resume` opens a new outbox on the same way.
//!
//! Each step waits for the host's answer to the one before, which is why a
//! `resume` during `Pausing` is only noted.

use super::outbox::{Outbox, Way};
use super::{Link, Session, Ui};
use crate::awake::Awake;
use macremote_proto::{Message, STANDBY_SINCE};
use std::sync::{Arc, Mutex};

/// Where the connection stands between two uses of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Standby {
    /// In use, or not connected.
    #[default]
    Off,
    /// The host has not answered yet.
    Pausing,
    On {
        locked: bool,
        /// The host was to be locked, and it was not.
        lock_failed: bool,
    },
    /// The host wakes its display and starts its video.
    Resuming {
        /// As in `On`: the user may have resumed before they could see it there.
        lock_failed: bool,
    },
}

const LOCK_FAILED: &str = "The host could not lock its screen";

#[derive(Default)]
pub(super) struct Shared(Mutex<State>);

#[derive(Default)]
struct State {
    now: Standby,
    /// The user wants to go on, but the host has not paused yet.
    resume_wanted: bool,
    /// To the host while the outbox is closed. `None` while not connected.
    way: Option<Way>,
    /// Video frames below this number are from before the last pause.
    first_frame: u32,
    /// So are the host's messages about the clipboard up to this one.
    clipboard_before: u32,
    awake: Option<Awake>,
}

impl Link {
    pub fn standby(&self) -> Standby {
        let state = self.standby.0.lock().unwrap();
        match state.now {
            Standby::Pausing if state.resume_wanted => Standby::Resuming { lock_failed: false },
            now => now,
        }
    }

    /// Whether a host is connected that can pause.
    pub fn standby_usable(&self) -> bool {
        let live = self.live.lock().unwrap();
        live.connected && live.version >= STANDBY_SINCE
    }

    /// Stops the video, the input and the clipboard, and locks the host's
    /// screen if told to. The connection stays. Returns at once.
    pub fn pause(&self, lock_screen: bool) {
        if !self.standby_usable() {
            return;
        }
        let mut state = self.standby.0.lock().unwrap();
        let Some(way) = state.way.clone().filter(|_| state.now == Standby::Off) else { return };
        // First, so that nothing of what is sent meanwhile follows the pause.
        self.close_outbox();
        self.views_paused();
        way.send(&Message::Pause { lock_screen });
        state.now = Standby::Pausing;
        state.resume_wanted = false;
        state.awake = Some(Awake::hold());
        drop(state);
        self.clipboard_disconnected();
    }

    /// Goes on where `pause` stopped, with a fresh picture. Returns at once.
    pub fn resume(&self) {
        let mut state = self.standby.0.lock().unwrap();
        match state.now {
            Standby::Pausing => state.resume_wanted = true,
            Standby::On { .. } => self.ask_to_resume(&mut state),
            Standby::Off | Standby::Resuming { .. } => {}
        }
    }

    fn ask_to_resume(&self, state: &mut State) {
        let Some(way) = state.way.clone() else { return };
        let outbox = Outbox::new(way.clone());
        if self.session() == Session::Views {
            way.send(&Message::Resume);
            *self.outbox.lock().unwrap() = Some(outbox);
            self.views_resumed(way);
        } else {
            self.desktop.decoding.resume(&outbox, state.first_frame);
            self.desktop.figures.lock().unwrap().start_afresh("resumed");
            // The window may have changed meanwhile. Before the rest, so that
            // the first picture has the right size.
            way.send(&self.desktop.ceiling().message());
            way.send(&Message::Resume);
            *self.outbox.lock().unwrap() = Some(outbox);
        }
        let lock_failed = matches!(state.now, Standby::On { lock_failed: true, .. });
        state.now = Standby::Resuming { lock_failed };
        state.resume_wanted = false;
    }

    /// The host's answer to `Pause`.
    pub(super) fn on_paused(&self, paused: Paused, ui: &dyn Ui) {
        let mut state = self.standby.0.lock().unwrap();
        if state.now != Standby::Pausing {
            return;
        }
        let Paused { first_frame, clipboard_sent, locked, lock_failed } = paused;
        (state.first_frame, state.clipboard_before) = (first_frame, clipboard_sent);
        // It may have locked just after the host stopped waiting for it.
        state.now = Standby::On { locked, lock_failed: lock_failed && !locked };
        self.live.lock().unwrap().locked = locked;
        if state.resume_wanted {
            self.ask_to_resume(&mut state);
        }
        drop(state);
        ui.standby();
    }

    /// The host's answer to `Resume`.
    pub(super) fn on_resumed(&self, locked: bool, ui: &dyn Ui) {
        let mut state = self.standby.0.lock().unwrap();
        let Standby::Resuming { lock_failed } = state.now else { return };
        state.now = Standby::Off;
        state.awake = None;
        self.live.lock().unwrap().locked = locked;
        drop(state);
        self.views_locked(locked);
        self.clipboard_connected();
        if lock_failed && !locked {
            // The window may have said so only for a moment, or not at all.
            self.notice(LOCK_FAILED);
        }
        ui.standby();
    }

    /// The host's screen was locked or unlocked, or is as it was.
    pub(super) fn on_lock_state(&self, locked: bool, ui: &dyn Ui) {
        let was_locked = std::mem::replace(&mut self.live.lock().unwrap().locked, locked);
        let mut state = self.standby.0.lock().unwrap();
        let before = state.now;
        match &mut state.now {
            Standby::On { locked: now, lock_failed } => {
                *now = locked;
                *lock_failed &= !locked;
            }
            Standby::Resuming { lock_failed } => *lock_failed &= !locked,
            Standby::Off | Standby::Pausing => {}
        }
        let changed = state.now != before;
        let in_use = state.now == Standby::Off;
        drop(state);
        if in_use && (self.views_locked(locked) || was_locked != locked) {
            self.clipboard_follows();
            ui.views();
        }
        if changed {
            ui.standby();
        }
    }

    /// The connection is there, and this is the way to its host.
    pub(super) fn standby_connected(&self, way: Way) {
        *self.standby.0.lock().unwrap() = State { way: Some(way), ..State::default() };
    }

    /// The connection is over: nothing goes to its host or is taken from it any
    /// more, and this Mac may go to sleep again. Returns whether the user was on
    /// a break, and not about to come back.
    pub(super) fn standby_disconnected(&self) -> bool {
        let mut now = self.standby.0.lock().unwrap();
        let state = std::mem::take(&mut *now);
        // With that: what came before a pause would pass for new from here on.
        self.close_outbox();
        drop(now);
        !state.resume_wanted && matches!(state.now, Standby::Pausing | Standby::On { .. })
    }

    /// The number of the first video frame that is wanted now; `None` while
    /// none is.
    pub(super) fn first_frame(&self) -> Option<u32> {
        let state = self.standby.0.lock().unwrap();
        matches!(state.now, Standby::Off | Standby::Resuming { .. }).then_some(state.first_frame)
    }

    /// The way to the host, if its message number `number` about the clipboard,
    /// counted from 1, belongs to the present use of the connection. Whatever
    /// is done about that message has to go by this one: a pause closes it, and
    /// the one there is by then would let an old text through.
    pub(super) fn clipboard_from(&self, number: u32) -> Option<Arc<Outbox>> {
        let state = self.standby.0.lock().unwrap();
        let current = state.now == Standby::Off && number > state.clipboard_before;
        // Still under the lock, which a pause takes as well.
        current.then(|| self.outbox.lock().unwrap().clone()).flatten()
    }
}

/// `Message::Paused`.
pub(super) struct Paused {
    pub first_frame: u32,
    pub clipboard_sent: u32,
    pub locked: bool,
    pub lock_failed: bool,
}

#[cfg(test)]
mod tests;
