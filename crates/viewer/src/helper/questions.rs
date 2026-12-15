//! One question at a time: the viewer hands the window a frame and waits to hear
//! what became of it. So no more than one frame is ever on its way, however
//! slow the window is, and what is told to the host about a frame is true.

use crate::display::ShowError;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub(super) struct Questions {
    state: Mutex<State>,
    changed: Condvar,
    /// An answer takes no longer, or the caller goes on without it.
    patience: Duration,
}

#[derive(Default)]
struct State {
    /// The window is there. Until then a question waits: the first frame is
    /// the one that all others build on.
    begun: bool,
    ended: bool,
    last: u32,
    /// Asked and not answered yet, also when nobody waits for it any more.
    open: Option<(u32, Instant)>,
    answer: Option<Result<(), ShowError>>,
}

impl Questions {
    pub fn new(patience: Duration) -> Questions {
        Questions { state: Mutex::default(), changed: Condvar::new(), patience }
    }

    pub fn begin(&self) {
        self.change(|state| state.begun = true);
    }

    /// Every question is answered with `NoAnswer` from now on, also one that
    /// somebody waits for.
    pub fn end(&self) {
        self.change(|state| state.ended = true);
    }

    /// Asks with the number it is given and waits for the answer. Asks nothing
    /// as long as an earlier question is open.
    pub fn ask(&self, send: impl FnOnce(u32)) -> Result<(), ShowError> {
        let state = self.state.lock().unwrap();
        let state = self.changed.wait_while(state, |state| !state.begun && !state.ended).unwrap();
        let deadline = Instant::now() + self.patience;
        let still_open = |state: &mut State| state.open.is_some() && !state.ended;
        let (mut state, late) = self.changed.wait_timeout_while(state, self.patience, still_open).unwrap();
        if late.timed_out() || state.ended {
            return Err(ShowError::NoAnswer);
        }
        state.last = state.last.wrapping_add(1);
        (state.open, state.answer) = (Some((state.last, Instant::now())), None);
        send(state.last);
        let left = deadline.saturating_duration_since(Instant::now());
        let (mut state, _) = self.changed.wait_timeout_while(state, left, still_open).unwrap();
        state.answer.take().unwrap_or(Err(ShowError::NoAnswer))
    }

    /// Returns whether that was the open question.
    pub fn answer(&self, question: u32, outcome: Result<(), ShowError>) -> bool {
        let mut state = self.state.lock().unwrap();
        let asked = state.open.is_some_and(|(open, _)| open == question);
        if asked {
            (state.open, state.answer) = (None, Some(outcome));
            self.changed.notify_all();
        }
        asked
    }

    /// For how long the open question has been so.
    pub fn open_for(&self) -> Duration {
        self.state.lock().unwrap().open.map_or(Duration::ZERO, |(_, since)| since.elapsed())
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};

    const LONG: Duration = Duration::from_secs(60);
    const SHORT: Duration = Duration::from_millis(5);

    fn begun(patience: Duration) -> Arc<Questions> {
        let questions = Arc::new(Questions::new(patience));
        questions.begin();
        questions
    }

    #[test]
    fn who_asks_gets_the_answer_to_that_question() {
        let questions = begun(LONG);
        let (ask, asked) = mpsc::channel();
        let window = questions.clone();
        std::thread::spawn(move || {
            for question in asked {
                assert!(!window.answer(question + 1, Ok(())), "not asked");
                assert!(window.answer(question, if question == 2 { Err(ShowError::NoFormat) } else { Ok(()) }));
                assert!(!window.answer(question, Ok(())), "answered already");
            }
        });
        let outcomes = [(); 3].map(|()| questions.ask(|question| ask.send(question).unwrap()));
        assert_eq!(outcomes, [Ok(()), Err(ShowError::NoFormat), Ok(())]);
        assert_eq!(questions.open_for(), Duration::ZERO);
    }

    #[test]
    fn nothing_is_asked_while_an_answer_is_outstanding() {
        let questions = begun(SHORT);
        let mut asked = Vec::new();
        assert_eq!(questions.ask(|question| asked.push(question)), Err(ShowError::NoAnswer));
        assert_eq!(questions.ask(|question| asked.push(question)), Err(ShowError::NoAnswer));
        assert_eq!(asked, [1], "the second frame stays here");
        assert!(questions.open_for() > SHORT, "that is how a window that is stuck is told");
        assert!(questions.answer(1, Ok(())), "late, and nobody waits for it");
        assert_eq!(questions.ask(|question| asked.push(question)), Err(ShowError::NoAnswer), "not the old answer");
        assert_eq!(asked, [1, 2]);
    }

    #[test]
    fn a_question_waits_for_the_window_to_be_there() {
        let questions = Arc::new(Questions::new(LONG));
        let (ask, asked) = mpsc::channel();
        let caller = questions.clone();
        let outcome = std::thread::spawn(move || caller.ask(|question| ask.send(question).unwrap()));
        assert!(asked.recv_timeout(SHORT).is_err());
        questions.begin();
        assert!(questions.answer(asked.recv().unwrap(), Ok(())));
        assert_eq!(outcome.join().unwrap(), Ok(()));
    }

    #[test]
    fn the_end_wakes_whoever_waits() {
        for begins in [true, false] {
            let questions = Arc::new(Questions::new(LONG));
            let (ask, asked) = mpsc::channel();
            let caller = questions.clone();
            let outcome = std::thread::spawn(move || caller.ask(|question| ask.send(question).unwrap()));
            if begins {
                questions.begin();
                asked.recv().unwrap();
            }
            questions.end();
            assert_eq!(outcome.join().unwrap(), Err(ShowError::NoAnswer));
            assert_eq!(questions.ask(|_| panic!("asked after the end")), Err(ShowError::NoAnswer));
        }
    }
}
