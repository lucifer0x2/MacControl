//! Looking at a window that does not have the focus, or is not on screen: how
//! rarely, and when it is taken for closed.

use std::time::Duration;

/// A look that took longer than this is one at a busy app.
const QUICK: Duration = Duration::from_millis(30);
/// Such an app is left alone for this long at first, and twice as long each time
/// until `LONGEST`.
const FIRST: Duration = Duration::from_secs(10);
const LONGEST: Duration = Duration::from_secs(80);

/// The pauses between looks at an app that holds them up.
#[derive(Default)]
pub struct Rest {
    until: Duration,
    last: Duration,
}

impl Rest {
    pub fn is_over(&self, now: Duration) -> bool {
        now >= self.until
    }

    pub fn after(&mut self, began: Duration, over: Duration) {
        self.last = if over - began <= QUICK { Duration::ZERO } else { (self.last * 2).clamp(FIRST, LONGEST) };
        self.until = over + self.last;
    }
}

/// An app may close a window and keep it for later. To the window server that
/// is the same as one that is minimised or on another Space.
#[derive(Default)]
pub struct Closing {
    since: Option<Duration>,
    told: bool,
}

/// How long the app has to say that it has no such window.
const GONE_FOR: Duration = Duration::from_secs(2);

impl Closing {
    /// `still_has` is what the app says, if anything. Returns true, once, when
    /// the window counts as closed.
    pub fn saw(&mut self, now: Duration, still_has: Option<bool>) -> bool {
        match still_has {
            Some(true) => self.since = None,
            Some(false) => {
                let since = *self.since.get_or_insert(now);
                if now >= since + GONE_FOR {
                    return !std::mem::replace(&mut self.told, true);
                }
            }
            None => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn an_app_that_holds_up_looks_is_looked_at_more_and_more_rarely() {
        let (mut rest, mut now, mut looks) = (Rest::default(), ms(0), 0);
        while now < Duration::from_secs(600) {
            if rest.is_over(now) {
                looks += 1;
                rest.after(now, now + ms(250));
            }
            now += ms(250);
        }
        assert_eq!(looks, 10, "in ten minutes");
        rest.after(now, now + ms(3));
        assert!(rest.is_over(now + ms(3)), "it answers again");
    }

    #[test]
    fn a_window_is_closed_once_its_app_has_said_so_for_a_while() {
        let mut closing = Closing::default();
        assert!(!closing.saw(ms(0), Some(false)));
        assert!(!closing.saw(ms(1000), Some(true)), "it is back");
        assert!(!closing.saw(ms(2000), Some(false)));
        assert!(!closing.saw(ms(3000), None), "no answer changes nothing");
        assert!(!closing.saw(ms(3900), Some(false)));
        assert!(closing.saw(ms(4000), Some(false)));
        assert!(!closing.saw(ms(4100), Some(false)), "said once");
    }

    #[test]
    fn an_app_that_never_answers_has_closed_nothing() {
        let mut closing = Closing::default();
        assert!((0..100).all(|second| !closing.saw(ms(second * 1000), None)));
    }
}
