//! Which generation of each view is the current one. Both sides keep this:
//! the host by the messages it gets, the viewer by the ones it sends.

use super::ViewKey;
use std::collections::BTreeMap;

struct Newest {
    generation: u32,
    running: bool,
}

#[derive(Default)]
pub struct Generations {
    views: BTreeMap<u16, Newest>,
}

impl Generations {
    /// This generation is the view's current one from now on, and no longer
    /// the one before it. False, and nothing changes, when the view has had
    /// this one or a higher one, also if that was stopped since.
    pub fn start(&mut self, key: ViewKey) -> bool {
        if self.views.get(&key.view).is_some_and(|newest| key.generation <= newest.generation) {
            return false;
        }
        self.views.insert(key.view, Newest { generation: key.generation, running: true });
        true
    }

    /// Ends this generation and every older one: none of them can start any
    /// more. Returns the one that was current and is not now.
    pub fn stop(&mut self, key: ViewKey) -> Option<ViewKey> {
        let current = self.current(key.view);
        if current.is_some_and(|current| current.generation > key.generation) {
            return None;
        }
        let newest = self.views.entry(key.view).or_insert(Newest { generation: 0, running: false });
        newest.generation = newest.generation.max(key.generation);
        newest.running = false;
        current
    }

    /// The view as it runs now; `None` while it is stopped.
    pub fn current(&self, view: u16) -> Option<ViewKey> {
        let newest = self.views.get(&view).filter(|newest| newest.running)?;
        Some(ViewKey { view, generation: newest.generation })
    }

    pub fn is_current(&self, key: ViewKey) -> bool {
        self.current(key.view) == Some(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(view: u16, generation: u32) -> ViewKey {
        ViewKey { view, generation }
    }

    #[test]
    fn a_view_starts_only_with_a_higher_generation() {
        let mut views = Generations::default();
        assert_eq!(views.current(0), None);
        assert!(views.start(key(0, 4)));
        assert!(!views.start(key(0, 4)), "a request that came twice");
        assert!(!views.start(key(0, 3)));
        assert!(views.is_current(key(0, 4)));
        assert!(views.start(key(0, 9)), "also without a stop in between");
        assert!(!views.is_current(key(0, 4)));
        assert_eq!(views.current(0), Some(key(0, 9)));
    }

    #[test]
    fn a_stop_ends_its_generation_and_older_ones_but_never_a_newer_one() {
        let mut views = Generations::default();
        views.start(key(0, 4));
        assert_eq!(views.stop(key(0, 3)), None);
        assert!(views.is_current(key(0, 4)));
        assert_eq!(views.stop(key(0, 6)), Some(key(0, 4)));
        assert_eq!(views.stop(key(0, 6)), None, "nothing runs any more");
        for stopped in 4..=6 {
            assert!(!views.start(key(0, stopped)));
        }
        assert!(views.start(key(0, 7)));
    }

    #[test]
    fn views_know_nothing_of_each_other() {
        let mut views = Generations::default();
        views.start(key(0, 8));
        assert!(views.start(key(1, 1)));
        assert_eq!(views.stop(key(1, 1)), Some(key(1, 1)));
        assert!(views.is_current(key(0, 8)));
        assert_eq!(views.stop(key(2, 5)), None, "never started");
        assert!(!views.start(key(2, 5)));
    }
}
