//! Keys for the window. They wait for an app that is slow to answer, and none is
//! lost alone, see `tail`.

use super::{Moment, OneWindow, Report, AT_MOST};
use crate::input::fingers::Post;
use crate::window::{aim, Desktop, Refusal};
use macremote_proto::{Control, ViewOnly};
use std::time::Duration;

/// How often a key or a click is tried that waits for an app.
const WAIT_LOOK: Duration = Duration::from_millis(20);
/// For so long after a click the window may be on its way to the keyboard, and
/// keys wait for that too.
const ARRIVES_WITHIN: Duration = Duration::from_millis(500);

impl<D: Desktop, P: Post> OneWindow<D, P> {
    pub(super) fn key(&mut self, code: u16, down: bool, flags: u32, moment: Moment) -> Result<(), Refusal> {
        if !down {
            // One that is not held here was refused, or is somebody else's.
            if self.fingers.holds_key(code) {
                self.fingers.key(code, false, flags);
            }
            return Ok(());
        }
        let cut_off = self.tail.takes(moment.at, self.desktop.now());
        // What closes the menu that keeps the text out is no part of it.
        let closes_menu = Control::ViewOnly(ViewOnly::Menu).takes_key(code, flags);
        if let Some(why) = cut_off.filter(|why| *why != Refusal::Menu || !closes_menu) {
            self.tell_lost(why);
            return Ok(());
        }
        let checked = self.waiting(moment.until, || {
            let checked = aim::key(&self.window, code, flags, &self.desktop);
            let arrives = self.clicked.is_some_and(|clicked| self.desktop.now() < clicked + ARRIVES_WITHIN);
            match checked {
                Err(Refusal::OtherWindow | Refusal::OtherApp) if arrives => Err(Refusal::NoAnswer),
                checked => checked,
            }
        });
        match checked {
            // With the modifiers that the viewer says it has, whether they went
            // down here or were given up themselves.
            Ok(()) => self.fingers.key(code, true, flags),
            Err(why) => {
                // Nor may the modifiers stay down that belonged to it.
                self.fingers.release_keys();
                if why != Refusal::Unwanted {
                    self.tail.begins(moment.at, self.desktop.now(), why);
                    self.tell_lost(why);
                }
            }
        }
        checked
    }

    /// Checks until there is an answer, or the event has waited long enough.
    pub(super) fn waiting<T>(&self, until: Duration, check: impl Fn() -> Result<T, Refusal>) -> Result<T, Refusal> {
        loop {
            let now = self.desktop.now();
            if now >= until {
                return Err(Refusal::NoAnswer);
            }
            self.desktop.allow(&self.wanted, AT_MOST.min(until - now));
            match check() {
                Err(Refusal::NoAnswer) => self.desktop.wait(WAIT_LOOK),
                checked => return checked,
            }
        }
    }

    /// The viewer hears of lost keys at once.
    fn tell_lost(&mut self, why: Refusal) {
        if let Some(control) = self.watch.tell(why) {
            (self.reports)(Report::Control(control));
        }
    }
}
