//! Where a scroll stands in a gesture on a trackpad, or on a mouse that has
//! gestures, as AppKit reports it.

/// A gesture lets the app go on scrolling what it began with, whatever else
/// comes under the pointer, and lets the host's Mac add its own momentum once
/// the fingers are lifted. So the viewer does not send its own momentum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPhase {
    /// A wheel, or a device that says nothing about gestures: every event
    /// stands alone.
    None,
    /// Fingers rest on the surface and do not move yet. Stops the momentum of
    /// the scroll before.
    MayBegin,
    Began,
    Changed,
    Ended,
    Cancelled,
}

impl ScrollPhase {
    /// Whether it ends a gesture, which is carried out as a release is.
    pub fn ends(self) -> bool {
        matches!(self, ScrollPhase::Ended | ScrollPhase::Cancelled)
    }

    /// Whether it only goes on scrolling, so that two in a row are one that
    /// scrolls further.
    pub fn goes_on(self) -> bool {
        matches!(self, ScrollPhase::None | ScrollPhase::Changed)
    }

    pub(crate) fn to_byte(self) -> u8 {
        match self {
            ScrollPhase::None => 0,
            ScrollPhase::MayBegin => 1,
            ScrollPhase::Began => 2,
            ScrollPhase::Changed => 3,
            ScrollPhase::Ended => 4,
            ScrollPhase::Cancelled => 5,
        }
    }

    pub(crate) fn from_byte(byte: u8) -> Option<ScrollPhase> {
        Some(match byte {
            0 => ScrollPhase::None,
            1 => ScrollPhase::MayBegin,
            2 => ScrollPhase::Began,
            3 => ScrollPhase::Changed,
            4 => ScrollPhase::Ended,
            5 => ScrollPhase::Cancelled,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_phase_has_its_own_byte() {
        let all = [
            ScrollPhase::None,
            ScrollPhase::MayBegin,
            ScrollPhase::Began,
            ScrollPhase::Changed,
            ScrollPhase::Ended,
            ScrollPhase::Cancelled,
        ];
        for phase in all {
            assert_eq!(ScrollPhase::from_byte(phase.to_byte()), Some(phase));
        }
        assert_eq!(ScrollPhase::from_byte(6), None);
        let ending: Vec<bool> = all.iter().map(|phase| phase.ends()).collect();
        assert_eq!(ending, [false, false, false, false, true, true]);
        let going_on: Vec<bool> = all.iter().map(|phase| phase.goes_on()).collect();
        assert_eq!(going_on, [true, false, false, true, false, false]);
    }
}
