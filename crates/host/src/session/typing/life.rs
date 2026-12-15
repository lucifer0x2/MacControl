//! Whether a view is still open, for what the input thread does for it without
//! the focus: closing one view ends only its own work.

use crate::window::Wanted;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Shared by the end that opens and closes the view and the input thread.
pub struct Life {
    open: Arc<AtomicBool>,
    /// Held while something is done for the view.
    busy: Mutex<()>,
}

impl Life {
    pub fn new() -> Arc<Life> {
        Arc::new(Life { open: Arc::new(AtomicBool::new(true)), busy: Mutex::new(()) })
    }

    /// Nothing is begun for the view any more, and what is being done stops at
    /// its next question. Returns once that has stopped.
    pub fn end(&self) {
        self.open.store(false, SeqCst);
        drop(self.busy.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// `wanted` for as long as the view is open too, and the view held as busy
    /// until the guard goes. Nothing once it has ended.
    pub fn busy(&self, wanted: Wanted) -> Option<(Wanted, MutexGuard<'_, ()>)> {
        let held = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = wanted.while_open(&self.open);
        wanted.still().then_some((wanted, held))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ended_view_is_wanted_for_nothing() {
        let life = Life::new();
        let (wanted, held) = life.busy(Wanted::default()).expect("open");
        drop(held);
        life.end();
        assert!(!wanted.still(), "what was under way stops");
        assert!(life.busy(Wanted::default()).is_none(), "and nothing begins");
    }
}
