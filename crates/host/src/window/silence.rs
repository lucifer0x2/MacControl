//! Who has not answered lately, and is left alone for a while: each question
//! would hold up whoever asks, and all that waits behind this one.

use super::ax::Trouble;
use std::cell::RefCell;
use std::time::Duration;

/// Short enough for a key that waits to be tried several times.
const LEAVE_ALONE: Duration = Duration::from_millis(500);
/// Only who takes this long for it. macOS also says at once that it cannot
/// tell, for example while one app takes over from another; that costs nothing.
const SLOW: Duration = Duration::from_millis(100);

/// Stands for macOS' own answer about whatever app is in front.
pub const SYSTEM: i32 = 0;

/// By process, with the time until which it is not asked.
#[derive(Default)]
pub struct Silence(RefCell<Vec<(i32, Duration)>>);

impl Silence {
    pub fn ask<T>(
        &self,
        whom: i32,
        now: impl Fn() -> Duration,
        question: impl FnOnce() -> Result<T, Trouble>,
    ) -> Result<T, Trouble> {
        let began = now();
        self.0.borrow_mut().retain(|(_, until)| began < *until);
        if self.0.borrow().iter().any(|(silent, _)| *silent == whom) {
            return Err(Trouble::NoAnswer);
        }
        let answer = question();
        let over = now();
        if matches!(answer, Err(Trouble::NoAnswer)) && over >= began + SLOW {
            self.0.borrow_mut().push((whom, over + LEAVE_ALONE));
        }
        answer
    }

    /// There is a reason to try again.
    pub fn forget(&self, whom: i32) {
        self.0.borrow_mut().retain(|(silent, _)| *silent != whom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// A clock, and an app that hangs: each question to it takes 250 ms.
    #[derive(Default)]
    struct Hung {
        now: Cell<Duration>,
        asked: Cell<u32>,
        silence: Silence,
    }

    impl Hung {
        fn ask(&self, whom: i32, takes: u64) -> Result<(), Trouble> {
            let question = || {
                self.asked.set(self.asked.get() + 1);
                self.now.set(self.now.get() + Duration::from_millis(takes));
                Err(Trouble::NoAnswer)
            };
            self.silence.ask(whom, || self.now.get(), question)
        }
    }

    #[test]
    fn who_does_not_answer_is_asked_again_only_after_a_while() {
        let hung = Hung::default();
        for _ in 0..1000 {
            assert_eq!(hung.ask(SYSTEM, 250), Err(Trouble::NoAnswer));
            hung.now.set(hung.now.get() + Duration::from_millis(10));
        }
        assert_eq!(hung.asked.get(), 20, "in fifteen seconds of typing");
    }

    #[test]
    fn others_are_asked_meanwhile_and_whoever_says_no_at_once_stays_asked() {
        let hung = Hung::default();
        let _ = hung.ask(7, 250);
        assert_eq!(hung.silence.ask(8, || hung.now.get(), || Ok(5)), Ok(5));
        for _ in 0..10 {
            let _ = hung.ask(SYSTEM, 1);
        }
        assert_eq!(hung.asked.get(), 11);
        let _ = hung.ask(7, 250);
        assert_eq!(hung.asked.get(), 11, "that one is still left alone");
        hung.silence.forget(7);
        let _ = hung.ask(7, 250);
        assert_eq!(hung.asked.get(), 12);
    }
}
