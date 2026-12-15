//! Text must not arrive with a hole in it: a command with letters missing and
//! its Return is another command. So once a key has to be given up, all that
//! follow are, as if the user had stopped typing there, until they really have.
//! The same after a click that is lost: what was to be typed where that went
//! must not end up where the text was before.

use crate::window::Refusal;
use std::time::Duration;

/// Who has not pressed a key for this long begins something new.
const PAUSE: Duration = Duration::from_secs(1);

/// What is cut off of a text, if anything. All times count from the same moment.
#[derive(Default)]
pub struct Tail {
    cut: Option<Cut>,
}

#[derive(Clone, Copy)]
struct Cut {
    why: Refusal,
    /// When the last key of it was pressed.
    pressed: Duration,
    /// When that was given up, which can be much later. `None` as long as it is
    /// only a click that was lost.
    given_up: Option<Duration>,
}

impl Tail {
    /// A key that was pressed at `pressed` is given up now.
    pub fn begins(&mut self, pressed: Duration, now: Duration, why: Refusal) {
        self.cut = Some(Cut { why, pressed, given_up: Some(now) });
    }

    /// A click at that time was lost.
    pub fn begins_after_click(&mut self, clicked: Duration, why: Refusal) {
        let given_up = self.cut.and_then(|cut| cut.given_up);
        self.cut = Some(Cut { why, pressed: clicked, given_up });
    }

    /// Whether a key that was pressed at `pressed` belongs to what is cut off.
    /// Returns why that is.
    pub fn takes(&mut self, pressed: Duration, now: Duration) -> Option<Refusal> {
        let cut = self.cut.as_mut().filter(|cut| pressed < cut.pressed + PAUSE);
        match cut {
            Some(cut) => {
                (cut.pressed, cut.given_up) = (pressed.max(cut.pressed), Some(now));
                Some(cut.why)
            }
            None => {
                self.cut = None;
                None
            }
        }
    }

    /// The user has begun something new in another way: with a click into the
    /// window, or by coming back to it.
    pub fn ends(&mut self) {
        self.cut = None;
    }

    /// Why keys are being given up. Also for a while after the last one: more of
    /// them may be on their way.
    pub fn why(&self, now: Duration) -> Option<Refusal> {
        self.cut.filter(|cut| cut.given_up.is_some_and(|given_up| now < given_up + PAUSE)).map(|cut| cut.why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn everything_up_to_a_pause_goes_with_the_first_key_that_is_given_up() {
        let mut tail = Tail::default();
        assert_eq!(tail.takes(ms(0), ms(0)), None);
        tail.begins(ms(100), ms(2100), Refusal::NoAnswer);
        // They were pressed one after the other, and are all looked at now.
        for pressed in [200, 900, 1800, 2700] {
            assert_eq!(tail.takes(ms(pressed), ms(2100)), Some(Refusal::NoAnswer), "{pressed}");
        }
        assert_eq!(tail.takes(ms(3700), ms(3700)), None, "a second later");
        assert_eq!(tail.takes(ms(3800), ms(3800)), None, "and it is over with that");
    }

    #[test]
    fn a_lost_click_takes_what_follows_with_it_and_is_nothing_to_tell_of_by_itself() {
        let mut tail = Tail::default();
        tail.begins_after_click(ms(0), Refusal::Covered);
        assert_eq!(tail.why(ms(0)), None);
        assert_eq!(tail.takes(ms(500), ms(500)), Some(Refusal::Covered));
        assert_eq!(tail.why(ms(500)), Some(Refusal::Covered));
        tail.begins_after_click(ms(2000), Refusal::Covered);
        assert_eq!(tail.takes(ms(3000), ms(3000)), None, "the user has waited and seen");
    }

    #[test]
    fn it_is_told_for_as_long_as_keys_may_still_come() {
        let mut tail = Tail::default();
        tail.begins(ms(0), ms(2000), Refusal::Dialog);
        assert_eq!(tail.why(ms(2999)), Some(Refusal::Dialog));
        assert_eq!(tail.why(ms(3000)), None);
        tail.takes(ms(900), ms(2500));
        assert_eq!(tail.why(ms(3400)), Some(Refusal::Dialog));
        tail.ends();
        assert_eq!((tail.why(ms(3400)), tail.takes(ms(1000), ms(3400))), (None, None));
    }
}
