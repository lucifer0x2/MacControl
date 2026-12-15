//! What has happened so far, in order, for tests that wait for something and
//! for those that look back at all of it.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Nothing a test waits for takes this long, also on a busy Mac.
pub const SOON: Duration = Duration::from_secs(20);

/// Clones are the same log.
pub struct Log<T>(Arc<(Mutex<Vec<T>>, Condvar)>);

impl<T> Clone for Log<T> {
    fn clone(&self) -> Log<T> {
        Log(self.0.clone())
    }
}

impl<T> Default for Log<T> {
    fn default() -> Log<T> {
        Log(Arc::new((Mutex::new(Vec::new()), Condvar::new())))
    }
}

impl<T: Clone> Log<T> {
    pub fn note(&self, entry: T) {
        self.0 .0.lock().unwrap().push(entry);
        self.0 .1.notify_all();
    }

    pub fn all(&self) -> Vec<T> {
        self.0 .0.lock().unwrap().clone()
    }

    pub fn len(&self) -> usize {
        self.0 .0.lock().unwrap().len()
    }

    /// What `look` makes of all that was noted so far.
    pub fn with<R>(&self, look: impl FnOnce(&[T]) -> R) -> R {
        look(&self.0 .0.lock().unwrap())
    }

    /// Waits until `look` finds something in what was noted from the beginning.
    pub fn wait<R>(&self, what: &str, mut look: impl FnMut(&[T]) -> Option<R>) -> R {
        let deadline = Instant::now() + SOON;
        let mut entries = self.0 .0.lock().unwrap();
        loop {
            if let Some(found) = look(&entries) {
                return found;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "never: {what}");
            entries = self.0 .1.wait_timeout(entries, left).unwrap().0;
        }
    }
}

/// Waits for something that nobody notes.
pub fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let deadline = Instant::now() + SOON;
    while !is_so() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}
