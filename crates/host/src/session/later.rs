//! Something that takes its time, done on a thread of its own so that the
//! session's loop can look after everything else meanwhile.

use std::sync::mpsc::{self, Receiver, TryRecvError};

pub struct Later<T>(Receiver<T>);

impl<T: Send + 'static> Later<T> {
    /// Calls `wake` once `what` is done. If this has gone by then, its result
    /// is dropped right there.
    pub fn run(
        name: &str,
        what: impl FnOnce() -> T + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> Later<T> {
        let (done, result) = mpsc::channel();
        // Without a thread the result never comes, as if `what` had panicked.
        let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
            let _ = done.send(what());
            wake();
        });
        Later(result)
    }

    /// `None` while it goes on. `Some(None)` if there will be no result.
    pub fn look(&self) -> Option<Option<T>> {
        match self.0.try_recv() {
            Ok(result) => Some(Some(result)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }

    pub fn wait(&self) -> Option<T> {
        self.0.recv().ok()
    }
}
