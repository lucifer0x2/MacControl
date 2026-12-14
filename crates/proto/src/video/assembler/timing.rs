//! How long the assembler waits for what.
//!
//! Giving a frame up costs every frame until the recovery frame has arrived,
//! and under continuing loss that one is no easier to get through than what
//! is missing of the frame at hand: on the real path, giving up after 100 ms
//! turned one-second loss episodes into several seconds without a picture.
//! So frames are given up late: when asking again and again brings nothing,
//! or when the picture is far behind.

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Without a new fragment for this long, the rest of a frame counts as lost.
    pub tail_wait_ms: u64,
    /// A fragment asked for again is asked for once more after this long.
    /// Just above the round trip: shorter and every loss is repaired twice,
    /// longer and each further round of repair holds the picture up.
    pub resend_repeat_ms: u64,
    /// A frame nothing has arrived of for this long, although it was asked
    /// for, is given up.
    pub stall_ms: u64,
    /// A frame not complete this long after it was first heard of is given
    /// up even while fragments of it still arrive.
    pub give_up_ms: u64,
    /// A recovery asked for and not seen is asked for again after this long.
    pub recover_repeat_ms: u64,
    /// Frames on streams of their own (`Sequencer`): with the picture this
    /// far behind, the viewer asks the host to skip ahead. QUIC repairs
    /// those frames itself, so this is about lateness alone. A frame's
    /// repair under heavy loss takes several round trips, and skipping costs
    /// a recovery frame that needs the same repair, so not too early.
    pub behind_ms: u64,
}

impl Timing {
    /// The waits that fit a path with this round-trip time.
    pub fn for_round_trip(round_trip_ms: u64) -> Timing {
        // An answer takes a round trip plus the host's turn at sending it.
        let resend_repeat_ms = (round_trip_ms + (round_trip_ms / 4).max(8)).clamp(20, 300);
        Timing {
            tail_wait_ms: 15,
            resend_repeat_ms,
            stall_ms: (resend_repeat_ms * 6).max(250),
            give_up_ms: 600,
            recover_repeat_ms: (resend_repeat_ms * 4).max(200),
            behind_ms: (150 + 2 * round_trip_ms).clamp(200, 600),
        }
    }
}

impl Default for Timing {
    fn default() -> Self {
        Timing::for_round_trip(15)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waits_follow_the_round_trip() {
        let near = Timing::for_round_trip(12);
        assert_eq!((near.resend_repeat_ms, near.stall_ms, near.recover_repeat_ms), (20, 250, 200));
        let usual = Timing::for_round_trip(24);
        assert_eq!((usual.resend_repeat_ms, usual.stall_ms, usual.recover_repeat_ms), (32, 250, 200));
        let far = Timing::for_round_trip(80);
        assert_eq!((far.resend_repeat_ms, far.stall_ms, far.recover_repeat_ms), (100, 600, 400));
        assert_eq!(Timing::for_round_trip(5_000).resend_repeat_ms, 300);
        assert_eq!((near.behind_ms, usual.behind_ms, far.behind_ms), (200, 200, 310));
        assert_eq!(Timing::for_round_trip(5_000).behind_ms, 600);
    }
}
