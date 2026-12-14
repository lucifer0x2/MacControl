//! Frames the encoder has been asked to force, and whether they came out.
//!
//! In low-latency mode the rate controller may drop any frame, a forced one
//! included, so a request stays pending until a frame of the wanted kind is
//! really produced. One forced frame is in flight at a time.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// What a submitted frame is forced to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Force {
    Nothing,
    /// A frame that needs no other frame.
    Keyframe,
    /// A frame made from a long-term reference the viewer has confirmed. The
    /// encoder makes a keyframe instead when no reference is confirmed.
    Recovery,
}

/// What kind of frame came out of the encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Produced {
    pub keyframe: bool,
    /// Made from a confirmed long-term reference instead of the frame before.
    pub refreshed: bool,
}

#[derive(Default)]
pub struct Requests {
    keyframe: AtomicBool,
    recovery: AtomicBool,
    in_flight: AtomicBool,
}

impl Requests {
    pub fn want_keyframe(&self) {
        self.keyframe.store(true, SeqCst);
    }

    pub fn want_recovery(&self) {
        self.recovery.store(true, SeqCst);
    }

    pub fn pending(&self) -> bool {
        self.keyframe.load(SeqCst) || self.recovery.load(SeqCst)
    }

    /// A new encoder session knows no earlier frame: it starts with a
    /// keyframe, which is also all a pending recovery can get.
    pub fn new_session(&self) {
        self.keyframe.store(true, SeqCst);
        self.recovery.store(false, SeqCst);
        self.in_flight.store(false, SeqCst);
    }

    /// Decides what the frame about to be submitted is forced to be.
    pub fn begin(&self) -> Force {
        let force = if self.keyframe.load(SeqCst) {
            Force::Keyframe
        } else if self.recovery.load(SeqCst) {
            Force::Recovery
        } else {
            return Force::Nothing;
        };
        if self.in_flight.swap(true, SeqCst) {
            Force::Nothing
        } else {
            force
        }
    }

    /// The frame submitted with `force` came out as `produced`; `None` when
    /// it was dropped or the encoder refused it.
    pub fn finish(&self, force: Force, produced: Option<Produced>) {
        if force == Force::Nothing {
            return;
        }
        match produced {
            Some(Produced { keyframe: true, .. }) => {
                self.keyframe.store(false, SeqCst);
                self.recovery.store(false, SeqCst);
            }
            Some(Produced { refreshed: true, .. }) if force == Force::Recovery => self.recovery.store(false, SeqCst),
            _ => {}
        }
        self.in_flight.store(false, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Produced = Produced { keyframe: true, refreshed: false };
    const REFRESHED: Produced = Produced { keyframe: false, refreshed: true };
    const PLAIN: Produced = Produced { keyframe: false, refreshed: false };

    #[test]
    fn nothing_is_forced_without_a_request() {
        let r = Requests::default();
        assert_eq!(r.begin(), Force::Nothing);
        assert!(!r.pending());
    }

    #[test]
    fn a_keyframe_request_stays_until_a_keyframe_comes_out() {
        let r = Requests::default();
        r.want_keyframe();
        assert_eq!(r.begin(), Force::Keyframe);
        // While that frame is being encoded, the next one is not forced too.
        assert_eq!(r.begin(), Force::Nothing);
        r.finish(Force::Keyframe, None);
        assert!(r.pending());
        assert_eq!(r.begin(), Force::Keyframe);
        r.finish(Force::Keyframe, Some(PLAIN));
        assert_eq!(r.begin(), Force::Keyframe);
        r.finish(Force::Keyframe, Some(KEY));
        assert!(!r.pending());
        assert_eq!(r.begin(), Force::Nothing);
    }

    #[test]
    fn a_recovery_is_met_by_a_refreshed_frame_or_a_keyframe() {
        let r = Requests::default();
        r.want_recovery();
        assert_eq!(r.begin(), Force::Recovery);
        r.finish(Force::Recovery, Some(PLAIN));
        assert!(r.pending());
        assert_eq!(r.begin(), Force::Recovery);
        r.finish(Force::Recovery, Some(REFRESHED));
        assert!(!r.pending());

        r.want_recovery();
        assert_eq!(r.begin(), Force::Recovery);
        r.finish(Force::Recovery, Some(KEY));
        assert!(!r.pending());
    }

    #[test]
    fn a_keyframe_request_wins_and_settles_a_recovery_too() {
        let r = Requests::default();
        r.want_recovery();
        r.want_keyframe();
        assert_eq!(r.begin(), Force::Keyframe);
        r.finish(Force::Keyframe, Some(KEY));
        assert!(!r.pending());
    }

    #[test]
    fn frames_that_were_not_forced_change_nothing() {
        let r = Requests::default();
        r.want_recovery();
        assert_eq!(r.begin(), Force::Recovery);
        r.finish(Force::Nothing, Some(REFRESHED));
        assert!(r.pending());
        assert_eq!(r.begin(), Force::Nothing, "the forced frame is still in flight");
    }

    #[test]
    fn a_new_session_starts_with_a_keyframe_only() {
        let r = Requests::default();
        r.want_recovery();
        assert_eq!(r.begin(), Force::Recovery);
        r.new_session();
        assert_eq!(r.begin(), Force::Keyframe);
        r.finish(Force::Keyframe, Some(KEY));
        assert!(!r.pending());
    }
}
