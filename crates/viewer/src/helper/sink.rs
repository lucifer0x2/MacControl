//! The window as a place to put frames. Each is handed over and answered before
//! the next one, so whatever a slow window cannot take waits in the decoder's
//! queue, which knows which frames can be left out.

use super::{Ending, Label, Line, ToWindow, Wire};
use crate::display::{FrameSink, ShowError};
use macremote_proto::ViewKey;
use std::sync::Arc;

pub struct WindowSink {
    line: Arc<Line>,
    label: Option<Label>,
}

impl WindowSink {
    pub(super) fn new(line: Arc<Line>) -> WindowSink {
        WindowSink { line, label: None }
    }

    fn ask(&self, question: impl FnOnce(u32) -> ToWindow) -> Result<(), ShowError> {
        let mut room = true;
        let outcome = self.line.questions.ask(|number| room = self.line.out.push(question(number).encode()));
        if !room {
            self.line.hang_up(Ending::Stuck);
        }
        outcome
    }
}

impl FrameSink for WindowSink {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.ask(|question| ToWindow::Configure { question, parameter_sets: parameter_sets.to_vec() })
    }

    fn announce(&mut self, key: ViewKey, number: u32) {
        self.label = Some((key, number));
    }

    fn show(&mut self, data: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let label = self.label.take();
        self.ask(|question| ToWindow::Show { question, label, capture_us, data: data.to_vec() })
    }

    fn clear(&mut self) {
        self.line.say(ToWindow::Clear);
    }
}
