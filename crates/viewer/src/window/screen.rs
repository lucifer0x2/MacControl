//! What is done with the video that comes for the window: which frames are
//! shown, what is answered, and what follows for the rest of the window.

use super::gate::{Gate, Situation};
use crate::display::{FrameSink, ShowError};
use crate::helper::ToWindow;

pub(super) struct Screen<S> {
    sink: S,
    gate: Gate,
    /// Has come, but the frame it is for has not. It counts only with that one:
    /// a format does not say which view it is of.
    format: Option<Vec<Vec<u8>>>,
}

/// The number of a question, and what became of it.
pub(super) type Answer = (u32, Result<(), ShowError>);

impl<S: FrameSink> Screen<S> {
    pub fn new(sink: S) -> Screen<S> {
        Screen { sink, gate: Gate::default(), format: None }
    }

    pub fn situation(&self) -> Situation {
        self.gate.situation()
    }

    /// Takes what concerns the picture, and gives the rest back.
    pub fn take(&mut self, message: ToWindow) -> Result<Option<Answer>, ToWindow> {
        match message {
            ToWindow::State(key, state) => self.gate.set_state(key, state),
            ToWindow::Await(key) => {
                self.clear();
                self.gate.await_picture(key);
            }
            ToWindow::Cover(why) => {
                self.clear();
                self.gate.cover(why);
            }
            ToWindow::Clear => {
                self.clear();
                self.gate.cleared();
            }
            ToWindow::Configure { question, parameter_sets } => {
                self.format = Some(parameter_sets);
                return Ok(Some((question, Ok(()))));
            }
            ToWindow::Show { question, label, capture_us, data } => {
                let format = self.format.take();
                let outcome = match self.gate.lets_in(label) {
                    true => format
                        .map_or(Ok(()), |format| self.sink.configure(&format))
                        .and_then(|()| self.sink.show(&data, capture_us)),
                    // As if it had come before any format.
                    false => Err(ShowError::NoFormat),
                };
                if outcome.is_ok() {
                    self.gate.shown(label);
                }
                return Ok(Some((question, outcome)));
            }
            other => return Err(other),
        }
        Ok(None)
    }

    /// The picture goes at once, and the format with it.
    pub fn clear(&mut self) {
        self.format = None;
        self.sink.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helper::Cover;
    use macremote_proto::{StopReason, ViewKey};
    use std::cell::RefCell;
    use std::rc::Rc;

    const FIRST: ViewKey = ViewKey { view: 1, generation: 1 };
    const SECOND: ViewKey = ViewKey { view: 1, generation: 2 };

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Did {
        Configure(u8),
        Show(u64),
        Clear,
    }

    /// Notes what it is given. Only for one thread, whatever it says.
    #[derive(Clone, Default)]
    struct Notes(Rc<RefCell<Vec<Did>>>);
    // SAFETY: the tests here have a single thread each.
    unsafe impl Send for Notes {}

    impl FrameSink for Notes {
        fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
            let first = parameter_sets.first().ok_or(ShowError::CoreMedia(-1))?;
            self.0.borrow_mut().push(Did::Configure(first[0]));
            Ok(())
        }
        fn show(&mut self, _: &[u8], capture_us: u64) -> Result<(), ShowError> {
            self.0.borrow_mut().push(Did::Show(capture_us));
            Ok(())
        }
        fn clear(&mut self) {
            self.0.borrow_mut().push(Did::Clear);
        }
    }

    struct Stage {
        screen: Screen<Notes>,
        notes: Notes,
    }

    impl Stage {
        fn awaiting(key: ViewKey) -> Stage {
            let notes = Notes::default();
            let mut stage = Stage { screen: Screen::new(notes.clone()), notes };
            stage.take(ToWindow::Await(key));
            stage.did();
            stage
        }

        fn take(&mut self, message: ToWindow) -> Option<Result<(), ShowError>> {
            let Ok(answer) = self.screen.take(message) else { panic!("that is about the picture") };
            answer.map(|(_, outcome)| outcome)
        }

        fn configure(&mut self, format: u8) {
            let parameter_sets = vec![vec![format]];
            assert_eq!(self.take(ToWindow::Configure { question: 1, parameter_sets }), Some(Ok(())));
        }

        fn show(&mut self, key: ViewKey, capture_us: u64) -> Result<(), ShowError> {
            let label = Some((key, capture_us as u32));
            self.take(ToWindow::Show { question: 2, label, capture_us, data: vec![] }).expect("an answer")
        }

        fn did(&mut self) -> Vec<Did> {
            self.notes.0.take()
        }
    }

    #[test]
    fn a_format_is_installed_with_the_frame_it_came_for() {
        let mut stage = Stage::awaiting(FIRST);
        stage.configure(7);
        assert_eq!(stage.did(), []);
        assert_eq!((stage.show(FIRST, 1), stage.show(FIRST, 2)), (Ok(()), Ok(())));
        assert_eq!(stage.did(), [Did::Configure(7), Did::Show(1), Did::Show(2)]);
        assert!(stage.screen.situation().picture);
    }

    #[test]
    fn nothing_from_before_a_lock_comes_through_after_it_not_even_a_format() {
        let mut stage = Stage::awaiting(FIRST);
        stage.take(ToWindow::Cover(Cover::Stopped(StopReason::Locked)));
        stage.configure(7);
        assert_eq!(stage.show(FIRST, 1), Err(ShowError::NoFormat));
        stage.take(ToWindow::Await(SECOND));
        stage.configure(7);
        assert_eq!(stage.show(FIRST, 2), Err(ShowError::NoFormat));
        assert_eq!(stage.did(), [Did::Clear, Did::Clear]);
        assert!(!stage.screen.situation().picture);
        stage.configure(8);
        assert_eq!(stage.show(SECOND, 0), Ok(()));
        assert_eq!(stage.did(), [Did::Configure(8), Did::Show(0)]);
    }

    #[test]
    fn a_format_that_is_no_good_is_the_answer_to_its_frame() {
        let mut stage = Stage::awaiting(FIRST);
        stage.take(ToWindow::Configure { question: 1, parameter_sets: vec![] });
        assert_eq!(stage.show(FIRST, 1), Err(ShowError::CoreMedia(-1)));
        assert!(!stage.screen.situation().picture);
        assert_eq!(stage.did(), []);
    }

    #[test]
    fn a_cleared_picture_takes_the_format_that_waits_with_it() {
        let mut stage = Stage::awaiting(FIRST);
        stage.configure(7);
        stage.take(ToWindow::Clear);
        assert_eq!(stage.show(FIRST, 1), Ok(()), "the real sink has no format now and says so");
        assert_eq!(stage.did(), [Did::Clear, Did::Show(1)]);
    }
}
