//! Who may ask macOS something that takes its time. An answer cannot be called
//! off, so a view that stops and starts all the time would leave one question
//! after another behind.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// So many views at once, including those that have ended since they asked.
const MOST: usize = 16;

/// Clones share the turns.
#[derive(Clone, Default)]
pub struct Turns(Arc<Mutex<BTreeSet<u16>>>);

/// Lasts until it is dropped.
pub struct Turn {
    turns: Turns,
    view: u16,
}

impl Turns {
    /// `None` while the view still has one, whatever generation took it, and
    /// while there are too many. `Later` wakes the session when one is over.
    pub fn take(&self, view: u16) -> Option<Turn> {
        let mut taken = self.0.lock().unwrap();
        let free = taken.len() < MOST && taken.insert(view);
        free.then(|| Turn { turns: self.clone(), view })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.turns.0.lock().unwrap().remove(&self.view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_has_one_turn_at_a_time_and_there_are_only_so_many() {
        let turns = Turns::default();
        let first = turns.take(0);
        assert!(first.is_some() && turns.take(0).is_none());
        let others: Vec<_> = (1..40).filter_map(|view| turns.take(view)).collect();
        assert_eq!(others.len(), MOST - 1);
        drop(first);
        assert!(turns.take(0).is_some());
    }
}
