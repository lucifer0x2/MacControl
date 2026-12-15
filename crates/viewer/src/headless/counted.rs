//! A sink that counts what it shows, for a viewer without a screen.

use crate::display::{FrameSink, ShowError};
use macremote_proto::ViewKey;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Clones count together, whatever the sink.
pub struct Counted<S>(Arc<Mutex<Inner<S>>>);

impl<S> Clone for Counted<S> {
    fn clone(&self) -> Self {
        Counted(self.0.clone())
    }
}

struct Inner<S> {
    sink: S,
    frames: u32,
    refused: u32,
    first: Option<Instant>,
}

impl<S: FrameSink> Counted<S> {
    pub fn new(sink: S) -> Counted<S> {
        Counted(Arc::new(Mutex::new(Inner { sink, frames: 0, refused: 0, first: None })))
    }

    /// Shown so far; refused ones do not count.
    pub fn frames(&self) -> u32 {
        self.0.lock().unwrap().frames
    }

    pub fn refused(&self) -> u32 {
        self.0.lock().unwrap().refused
    }

    /// When the first one was shown.
    pub fn first(&self) -> Option<Instant> {
        self.0.lock().unwrap().first
    }
}

impl<S: FrameSink> FrameSink for Counted<S> {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.0.lock().unwrap().sink.configure(parameter_sets)
    }

    fn announce(&mut self, key: ViewKey, number: u32) {
        self.0.lock().unwrap().sink.announce(key, number);
    }

    fn show(&mut self, data: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let mut inner = self.0.lock().unwrap();
        let shown = inner.sink.show(data, capture_us);
        match shown {
            Ok(()) => {
                inner.frames += 1;
                inner.first.get_or_insert_with(Instant::now);
            }
            Err(_) => inner.refused += 1,
        }
        shown
    }

    fn clear(&mut self) {
        self.0.lock().unwrap().sink.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Picky;

    impl FrameSink for Picky {
        fn configure(&mut self, _: &[Vec<u8>]) -> Result<(), ShowError> {
            Ok(())
        }
        fn show(&mut self, data: &[u8], _: u64) -> Result<(), ShowError> {
            if data.is_empty() {
                Err(ShowError::NoFormat)
            } else {
                Ok(())
            }
        }
        fn clear(&mut self) {}
    }

    #[test]
    fn shown_and_refused_frames_are_counted_apart() {
        let counted = Counted::new(Picky);
        let mut sink: Box<dyn FrameSink> = Box::new(counted.clone());
        assert_eq!(counted.first(), None);
        assert!(sink.show(&[1], 0).is_ok() && sink.show(&[], 0).is_err() && sink.show(&[2], 0).is_ok());
        assert_eq!((counted.frames(), counted.refused()), (2, 1));
        assert!(counted.first().is_some());
    }
}
