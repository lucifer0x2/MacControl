//! Keeps a viewer from asking faster than it is answered: the reader thread
//! stops reading, and QUIC then holds the viewer back. Without that everything
//! it asks would wait here, and every answer it does not take.

use std::sync::{Condvar, Mutex};

/// So many asks may be without their answer. A viewer that behaves has one or
/// two.
pub const MOST_ASKS: usize = 64;

#[derive(Default)]
struct State {
    asks: usize,
    /// The loop that answers is gone.
    over: bool,
}

#[derive(Default)]
pub struct Brake {
    state: Mutex<State>,
    eased: Condvar,
}

impl Brake {
    /// One more ask is on its way. Blocks while there are too many.
    pub fn ask(&self) {
        let state = self.state.lock().unwrap();
        let mut state = self.eased.wait_while(state, |state| state.asks >= MOST_ASKS && !state.over).unwrap();
        state.asks += 1;
    }

    /// So many have been answered, and the answers are on their way.
    pub fn ease(&self, answered: usize) {
        let mut state = self.state.lock().unwrap();
        state.asks = state.asks.saturating_sub(answered);
        self.eased.notify_all();
    }

    /// Nobody answers any more.
    pub fn release(&self) {
        self.state.lock().unwrap().over = true;
        self.eased.notify_all();
    }
}
