//! What AppKit says about a gesture of scrolling, as the host takes it.

use macremote_proto::ScrollPhase;
use objc2_app_kit::{NSEvent, NSEventPhase};

/// The phase of a scroll, or nothing for momentum: the host's Mac adds its own
/// once a gesture has ended, as it does for its own trackpad, and this Mac's
/// would come on top of it.
pub(super) fn phase(event: &NSEvent) -> Option<ScrollPhase> {
    phase_of(event.phase(), event.momentumPhase())
}

fn phase_of(phase: NSEventPhase, momentum: NSEventPhase) -> Option<ScrollPhase> {
    if momentum != NSEventPhase::None {
        return None;
    }
    Some(if phase.contains(NSEventPhase::MayBegin) {
        ScrollPhase::MayBegin
    } else if phase.contains(NSEventPhase::Began) {
        ScrollPhase::Began
    } else if phase.intersects(NSEventPhase::Changed | NSEventPhase::Stationary) {
        ScrollPhase::Changed
    } else if phase.contains(NSEventPhase::Ended) {
        ScrollPhase::Ended
    } else if phase.contains(NSEventPhase::Cancelled) {
        ScrollPhase::Cancelled
    } else {
        ScrollPhase::None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gesture_goes_to_the_host_and_its_momentum_does_not() {
        let none = NSEventPhase::None;
        let gesture = [
            (NSEventPhase::MayBegin, ScrollPhase::MayBegin),
            (NSEventPhase::Began, ScrollPhase::Began),
            (NSEventPhase::Changed, ScrollPhase::Changed),
            (NSEventPhase::Stationary, ScrollPhase::Changed),
            (NSEventPhase::Ended, ScrollPhase::Ended),
            (NSEventPhase::Cancelled, ScrollPhase::Cancelled),
            (none, ScrollPhase::None),
        ];
        for (phase, expected) in gesture {
            assert_eq!(phase_of(phase, none), Some(expected), "{phase:?}");
        }
        for momentum in [NSEventPhase::Began, NSEventPhase::Changed, NSEventPhase::Ended] {
            assert_eq!(phase_of(none, momentum), None);
        }
    }
}
