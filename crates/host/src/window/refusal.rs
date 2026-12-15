//! Why an event does not go to a window, and what the viewer is told of it.

use super::access::Unmatched;
use super::ax::Trouble;
use macremote_proto::{Control, ViewOnly};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The focus went to another view meanwhile, or the session pauses.
    Unwanted,
    Locked,
    /// Closed, off the screen, or its app ended.
    Gone,
    /// Its numbers belong to something else now.
    Replaced,
    /// Aimed at a picture of another size than the window has.
    Stale,
    /// A position or size that is none.
    Nonsense,
    NoAccess,
    /// Accessibility does not tell the window from another one, or not at all.
    Ambiguous,
    /// The app does not answer, or not soon enough.
    NoAnswer,
    /// A sheet or a dialog has to be answered first.
    Dialog,
    /// A menu of the app is open. Escape and clicks beside it still work.
    Menu,
    /// The keys would go to another window of the same app.
    OtherWindow,
    /// The keys would go to another app, or macOS does not say where.
    OtherApp,
    /// Something else is in front at that point.
    Covered,
}

impl From<Unmatched> for Refusal {
    fn from(unmatched: Unmatched) -> Refusal {
        match unmatched {
            Unmatched::Trouble(Trouble::NoAccess) => Refusal::NoAccess,
            Unmatched::Trouble(Trouble::NoAnswer) => Refusal::NoAnswer,
            Unmatched::Trouble(Trouble::Gone) => Refusal::Gone,
            Unmatched::Trouble(Trouble::Unwanted) => Refusal::Unwanted,
            Unmatched::Ambiguous | Unmatched::Missing | Unmatched::Trouble(Trouble::Nothing) => Refusal::Ambiguous,
        }
    }
}

impl Refusal {
    /// Whether it may be different once the window is in front.
    pub fn is_about_order(self) -> bool {
        matches!(self, Refusal::OtherWindow | Refusal::OtherApp | Refusal::Covered)
    }

    /// What it says about using the window at all, in a view that has the
    /// viewer's focus. `None` while the screen is locked, when there is nothing
    /// to say.
    pub fn control(self) -> Option<Control> {
        Some(Control::ViewOnly(match self {
            Refusal::Locked | Refusal::Unwanted => return None,
            Refusal::Gone | Refusal::Replaced => ViewOnly::NotOnScreen,
            Refusal::NoAccess => ViewOnly::NoPermission,
            Refusal::Ambiguous => ViewOnly::NotIdentified,
            Refusal::NoAnswer => ViewOnly::Busy,
            Refusal::Dialog => ViewOnly::Dialog,
            Refusal::Menu => ViewOnly::Menu,
            Refusal::OtherWindow | Refusal::OtherApp => ViewOnly::Behind,
            // About one event.
            Refusal::Stale | Refusal::Nonsense | Refusal::Covered => return Some(Control::Allowed),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_about_one_event_says_nothing_about_the_window() {
        for refusal in [Refusal::Covered, Refusal::Stale, Refusal::Nonsense] {
            assert_eq!(refusal.control(), Some(Control::Allowed), "{refusal:?}");
        }
        for (refusal, why) in [
            (Refusal::NoAccess, ViewOnly::NoPermission),
            (Refusal::Ambiguous, ViewOnly::NotIdentified),
            (Refusal::NoAnswer, ViewOnly::Busy),
            (Refusal::Dialog, ViewOnly::Dialog),
            (Refusal::Menu, ViewOnly::Menu),
            (Refusal::Gone, ViewOnly::NotOnScreen),
            (Refusal::OtherWindow, ViewOnly::Behind),
            (Refusal::OtherApp, ViewOnly::Behind),
        ] {
            assert_eq!(refusal.control(), Some(Control::ViewOnly(why)), "{refusal:?}");
        }
        assert_eq!((Refusal::Locked.control(), Refusal::Unwanted.control()), (None, None));
    }
}
