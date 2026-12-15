//! Desktop as one view among others: on or off as the user wants it, whatever
//! happens to the connection, and what is done when the host cannot show it.

use super::{Run, Session, State};
use crate::net::view::View;
use crate::net::Link;
use macremote_proto::{Message, Source, StopReason, ViewKey, DESKTOP};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long to wait before it is tried again after the first failure, the second
/// and so on; from then on always the last.
const AGAIN_AFTER_S: [u64; 4] = [2, 5, 15, 30];
/// A failure after this long is a first one again.
const RAN_WELL: Duration = Duration::from_secs(30);

/// How Desktop stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    /// The user has it switched off, or there is no connection.
    Off,
    /// Asked for.
    Starting,
    On,
    /// The host stopped it. It is wanted still, and tried again by itself if
    /// `again`.
    Failed {
        reason: StopReason,
        again: bool,
    },
}

pub(super) struct DesktopWish {
    pub wanted: bool,
    pub run: Option<Run>,
    pub trouble: Option<Trouble>,
    failures: usize,
}

impl Default for DesktopWish {
    fn default() -> DesktopWish {
        DesktopWish { wanted: true, run: None, trouble: None, failures: 0 }
    }
}

pub(super) struct Trouble {
    reason: StopReason,
    again_at: Option<Instant>,
}

/// When to try again after this many failures in a row, the last one included.
fn again_after(reason: StopReason, failures: usize) -> Option<Duration> {
    // Somebody has to change a setting on that Mac first.
    let hopeless = reason == StopReason::NoPermission;
    let step = failures.clamp(1, AGAIN_AFTER_S.len()) - 1;
    (!hopeless).then(|| Duration::from_secs(AGAIN_AFTER_S[step]))
}

impl Link {
    /// Whether the user wants to see Desktop. On until switched off, and kept
    /// from one connection to the next.
    pub fn desktop_wanted(&self) -> bool {
        self.views().desktop.wanted
    }

    /// Switches Desktop on or off. Returns at once, and what was asked for last
    /// holds. The picture goes at once, and one that is wanted comes back with a
    /// fresh key frame. A host without views always shows Desktop, so with one
    /// connected nothing happens.
    pub fn set_desktop(&self, on: bool) {
        let mut state = self.views();
        if state.session == Session::DesktopOnly {
            return;
        }
        state.desktop.wanted = on;
        // Asking for it again is also how the user has it tried again.
        (state.desktop.trouble, state.desktop.failures) = (None, 0);
        if on {
            state.start_desktop(&self.desktop, "Desktop on");
        } else if let Some(run) = state.desktop.run.take() {
            let key = run.key;
            state.end(run);
            if let Some(way) = &state.way {
                way.send(&Message::StopView(key));
            }
        } else {
            // That of a connection that was lost may still be there.
            self.desktop.decoding.clear_last();
        }
        state.sync_focus();
        drop(state);
        self.clipboard_follows();
    }

    pub fn desktop(&self) -> Desktop {
        let state = self.views();
        match (&state.desktop.run, &state.desktop.trouble) {
            _ if state.session == Session::DesktopOnly => Desktop::On,
            (Some(run), _) if run.started => Desktop::On,
            (Some(_), _) => Desktop::Starting,
            (None, Some(trouble)) => Desktop::Failed { reason: trouble.reason, again: trouble.again_at.is_some() },
            (None, None) => Desktop::Off,
        }
    }
}

impl State {
    /// If it is wanted and does not run.
    pub(super) fn start_desktop(&mut self, view: &Arc<View>, what: &'static str) {
        if self.desktop.wanted && self.desktop.run.is_none() {
            self.desktop.run = self.start(view, DESKTOP, Source::Desktop, what, |_| {});
        }
    }

    /// Returns whether it was about the one that runs.
    pub(super) fn desktop_started(&mut self, key: ViewKey) -> bool {
        let Some(run) = self.desktop.run.as_mut().filter(|run| run.key == key) else { return false };
        run.started = true;
        self.desktop.trouble = None;
        self.changes += 1;
        true
    }

    /// The host stopped Desktop although it is wanted. Returns whether it was
    /// about the one that runs.
    pub(super) fn desktop_stopped(&mut self, key: ViewKey, reason: StopReason) -> bool {
        let Some(run) = self.desktop.run.take_if(|run| run.key == key) else { return false };
        let now = Instant::now();
        if run.since.elapsed() >= RAN_WELL {
            self.desktop.failures = 0;
        }
        self.desktop.failures += 1;
        let again_at = again_after(reason, self.desktop.failures).map(|wait| now + wait);
        self.desktop.trouble = Some(Trouble { reason, again_at });
        self.end(run);
        self.sync_focus();
        true
    }

    /// Returns whether it was tried again.
    pub(super) fn retry_desktop(&mut self, view: &Arc<View>, now: Instant) -> bool {
        let due = |trouble: &Trouble| trouble.again_at.is_some_and(|at| now >= at);
        if self.desktop.run.is_some() || !self.desktop.trouble.as_ref().is_some_and(due) {
            return false;
        }
        self.start_desktop(view, "tried again");
        self.sync_focus();
        self.desktop.run.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_that_keeps_failing_is_asked_ever_less_often() {
        let waits: Vec<_> = (1..=6).map(|failures| again_after(StopReason::CaptureFailed, failures).unwrap()).collect();
        assert_eq!(waits.iter().map(Duration::as_secs).collect::<Vec<_>>(), [2, 5, 15, 30, 30, 30]);
    }

    #[test]
    fn a_missing_permission_does_not_come_by_itself() {
        assert_eq!(again_after(StopReason::NoPermission, 1), None);
    }
}
