//! Whether the window takes input, as the viewer is told: only what lasts is
//! said, so that a menu that opens and closes does not make the view flicker.

use crate::window::Refusal;
use macremote_proto::{Control, ViewOnly};
use std::time::Duration;

/// Looking means asking the app, so not more often than this.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How long something new has to last.
const LASTS: Duration = Duration::from_millis(150);
/// The same for being behind, as every window is while it is being raised.
const BEHIND_LASTS: Duration = Duration::from_millis(500);

const BEHIND: Control = Control::ViewOnly(ViewOnly::Behind);
const BUSY: Control = Control::ViewOnly(ViewOnly::Busy);

/// All times count from the same moment.
#[derive(Default)]
pub struct Watch {
    told: Option<Control>,
    /// What was seen instead, and since when.
    changing: Option<(Control, Duration)>,
    looked: Option<Duration>,
}

impl Watch {
    pub fn may_look(&self, now: Duration) -> bool {
        self.looked.is_none_or(|looked| now >= looked + LOOK_EVERY)
    }

    /// Whether the viewer keeps keys to itself for a reason that can be over at
    /// any moment.
    pub fn keeps_keys_out(&self) -> bool {
        matches!(self.told, Some(BEHIND | BUSY))
    }

    /// Keys are lost for this reason, which the viewer has to be told at once.
    pub fn tell(&mut self, why: Refusal) -> Option<Control> {
        let control = match why {
            // Of the click before them: another window is in front there,
            Refusal::Covered => Some(BEHIND),
            // or it was aimed at a picture that is out of date.
            Refusal::Stale => Some(BUSY),
            why => why.control(),
        };
        let control = control.filter(|control| self.told != Some(*control))?;
        (self.told, self.changing) = (Some(control), None);
        self.told
    }

    /// Returns what the viewer has to be told, if anything.
    pub fn saw(&mut self, now: Duration, seen: Result<(), Refusal>) -> Option<Control> {
        self.looked = Some(now);
        // An app that is slow to answer a look has cost the user nothing yet.
        let seen = seen.map_or_else(Refusal::control, |()| Some(Control::Allowed)).filter(|seen| *seen != BUSY)?;
        if self.told == Some(seen) {
            self.changing = None;
            return None;
        }
        let since = self.changing.filter(|(control, _)| *control == seen).map_or(now, |(_, since)| since);
        let lasts = match (self.told, seen) {
            (_, BEHIND) => BEHIND_LASTS,
            // The first time anything is better than nothing, and the user waits
            // to go on typing in a window that has the keyboard again.
            (None, _) | (Some(BEHIND | BUSY), Control::Allowed) => Duration::ZERO,
            _ => LASTS,
        };
        if now >= since + lasts {
            (self.told, self.changing) = (Some(seen), None);
            return self.told;
        }
        self.changing = Some((seen, since));
        if self.told.is_none() {
            self.told = Some(Control::Allowed); // until it has been behind for long enough
            return self.told;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::ViewOnly;

    const DIALOG: Control = Control::ViewOnly(ViewOnly::Dialog);

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn the_first_thing_seen_is_told_and_then_only_changes_that_last() {
        let mut watch = Watch::default();
        assert_eq!(watch.saw(ms(0), Ok(())), Some(Control::Allowed));
        assert_eq!(watch.saw(ms(250), Ok(())), None, "nothing new");
        assert_eq!(watch.saw(ms(500), Err(Refusal::Dialog)), None, "it may be gone in a moment");
        assert_eq!(watch.saw(ms(600), Err(Refusal::Dialog)), None);
        assert_eq!(watch.saw(ms(650), Err(Refusal::Dialog)), Some(DIALOG));
        assert_eq!(watch.saw(ms(900), Err(Refusal::Dialog)), None, "told once");
        assert_eq!(watch.saw(ms(1000), Ok(())), None);
        assert_eq!(watch.saw(ms(1250), Ok(())), Some(Control::Allowed));
    }

    #[test]
    fn what_comes_and_goes_is_never_told() {
        let mut watch = Watch::default();
        watch.saw(ms(0), Ok(()));
        for round in 1..200 {
            let seen = match round % 3 {
                0 => Err(Refusal::Menu),
                1 => Err(Refusal::Dialog),
                _ => Ok(()),
            };
            assert_eq!(watch.saw(ms(round * 100), seen), None);
        }
    }

    #[test]
    fn a_covered_window_is_not_view_only_and_a_locked_screen_says_nothing() {
        let mut watch = Watch::default();
        assert_eq!(watch.saw(ms(0), Err(Refusal::Locked)), None, "nothing is known yet");
        assert_eq!(watch.saw(ms(100), Err(Refusal::Covered)), Some(Control::Allowed));
        for at in 2..20 {
            assert_eq!(watch.saw(ms(at * 100), Err(Refusal::Covered)), None);
            assert_eq!(watch.saw(ms(at * 100 + 50), Err(Refusal::Locked)), None);
        }
    }

    #[test]
    fn a_window_is_behind_only_after_half_a_second_and_back_at_once() {
        let mut watch = Watch::default();
        assert_eq!(watch.saw(ms(0), Err(Refusal::OtherApp)), Some(Control::Allowed), "it may be on its way");
        assert_eq!(watch.saw(ms(250), Err(Refusal::OtherWindow)), None);
        assert_eq!(watch.saw(ms(499), Err(Refusal::OtherApp)), None);
        assert_eq!(watch.saw(ms(500), Err(Refusal::OtherApp)), Some(BEHIND));
        assert!(watch.keeps_keys_out());
        assert_eq!(watch.saw(ms(600), Ok(())), Some(Control::Allowed));
        for at in 7..40 {
            let seen = if at % 5 == 0 { Ok(()) } else { Err(Refusal::OtherWindow) };
            assert_eq!(watch.saw(ms(at * 100), seen), None, "it never lasts");
        }
    }

    #[test]
    fn lost_keys_are_told_at_once_and_a_slow_look_is_not() {
        let mut watch = Watch::default();
        assert_eq!(watch.saw(ms(0), Err(Refusal::NoAnswer)), None, "nothing is known yet");
        watch.saw(ms(100), Ok(()));
        for at in 2..20 {
            assert_eq!(watch.saw(ms(at * 100), Err(Refusal::NoAnswer)), None);
        }
        assert_eq!(watch.tell(Refusal::NoAnswer), Some(BUSY));
        assert_eq!(watch.tell(Refusal::NoAnswer), None, "once");
        assert_eq!(watch.tell(Refusal::Dialog), Some(DIALOG));
        assert_eq!(watch.tell(Refusal::Locked), None, "nothing to say");
        watch.tell(Refusal::NoAnswer);
        assert_eq!(watch.saw(ms(2000), Err(Refusal::NoAnswer)), None, "still busy");
        assert_eq!(watch.saw(ms(2100), Ok(())), Some(Control::Allowed), "and at once when it is over");
    }

    #[test]
    fn a_window_behind_that_gets_a_dialog_says_so_after_the_usual_time() {
        let mut watch = Watch::default();
        watch.saw(ms(0), Err(Refusal::OtherApp));
        assert_eq!(watch.saw(ms(500), Err(Refusal::OtherApp)), Some(BEHIND));
        assert_eq!(watch.saw(ms(600), Err(Refusal::Dialog)), None);
        assert_eq!(watch.saw(ms(750), Err(Refusal::Dialog)), Some(DIALOG));
    }

    #[test]
    fn a_storm_of_refusals_does_not_become_a_storm_of_questions() {
        let mut watch = Watch::default();
        let asked = (0..1000).filter(|at| watch.may_look(ms(*at)) && watch.saw(ms(*at), Ok(())).is_none()).count();
        assert_eq!(asked, 9, "once in 100 ms after the first");
    }
}
