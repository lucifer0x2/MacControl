//! What waits for the writer thread, with the age of the oldest item as the
//! host's own congestion signal. Next to the queue there is an urgent lane
//! for what the viewer is already waiting for; it is served first and does
//! not count as backlog.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::Instant;

struct State<T> {
    items: VecDeque<(Instant, T)>,
    urgent: VecDeque<T>,
    /// When the item now being written was queued.
    writing_since: Option<Instant>,
    closed: bool,
}

pub struct SendQueue<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

impl<T> Default for SendQueue<T> {
    fn default() -> Self {
        let state = State { items: VecDeque::new(), urgent: VecDeque::new(), writing_since: None, closed: false };
        SendQueue { state: Mutex::new(state), ready: Condvar::new() }
    }
}

impl<T> SendQueue<T> {
    pub fn push(&self, item: T) {
        self.push_at(Instant::now(), item);
    }

    fn push_at(&self, now: Instant, item: T) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            state.items.push_back((now, item));
            self.ready.notify_one();
        }
    }

    /// Goes out before everything queued with `push`.
    pub fn push_urgent(&self, item: T) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            state.urgent.push_back(item);
            self.ready.notify_one();
        }
    }

    /// Blocks for the next item; `None` once the queue is closed. An item
    /// from the queue counts as unsent until `sent` is called.
    pub fn pop(&self) -> Option<T> {
        let mut state = self.state.lock().unwrap();
        loop {
            if state.closed {
                return None;
            }
            if let Some(item) = state.urgent.pop_front() {
                return Some(item);
            }
            if let Some((queued, item)) = state.items.pop_front() {
                state.writing_since = Some(queued);
                return Some(item);
            }
            state = self.ready.wait(state).unwrap();
        }
    }

    /// An urgent item if one waits; for a writer in the middle of a long item.
    pub fn take_urgent(&self) -> Option<T> {
        self.state.lock().unwrap().urgent.pop_front()
    }

    /// Takes out the items that `unwanted` picks, the urgent ones too; the one
    /// being written stays. Returns how many went.
    pub fn discard(&self, unwanted: impl Fn(&T) -> bool) -> usize {
        let mut state = self.state.lock().unwrap();
        let before = state.items.len() + state.urgent.len();
        state.items.retain(|(_, item)| !unwanted(item));
        state.urgent.retain(|item| !unwanted(item));
        before - state.items.len() - state.urgent.len()
    }

    /// The item returned by the last `pop` has been handed to the transport.
    pub fn sent(&self) {
        self.state.lock().unwrap().writing_since = None;
    }

    /// How long the oldest queued item that has not been written has waited.
    pub fn backlog_ms(&self) -> u32 {
        self.backlog_ms_at(Instant::now())
    }

    fn backlog_ms_at(&self, now: Instant) -> u32 {
        let state = self.state.lock().unwrap();
        let oldest = state.writing_since.or_else(|| state.items.front().map(|(t, _)| *t));
        oldest.map_or(0, |t| now.saturating_duration_since(t).as_millis() as u32)
    }

    pub fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.items.clear();
        state.urgent.clear();
        state.writing_since = None;
        self.ready.notify_all();
    }

    #[cfg(test)]
    fn is_closed(&self) -> bool {
        self.state.lock().unwrap().closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn backlog_is_the_age_of_the_oldest_unsent_message() {
        let q = SendQueue::<Vec<u8>>::default();
        let t0 = Instant::now();
        assert_eq!(q.backlog_ms_at(t0), 0);
        q.push_at(t0, vec![1]);
        q.push_at(t0 + Duration::from_millis(40), vec![2]);
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(100)), 100);

        // Popped but not yet written still counts.
        assert_eq!(q.pop(), Some(vec![1]));
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(120)), 120);
        q.sent();
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(120)), 80);

        assert_eq!(q.pop(), Some(vec![2]));
        q.sent();
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(500)), 0);
    }

    #[test]
    fn messages_come_out_in_order() {
        let q = SendQueue::<Vec<u8>>::default();
        for i in 0..5u8 {
            q.push(vec![i]);
        }
        for i in 0..5u8 {
            assert_eq!(q.pop(), Some(vec![i]));
            q.sent();
        }
    }

    #[test]
    fn urgent_items_go_first_and_are_no_backlog() {
        let q = SendQueue::<u8>::default();
        let t0 = Instant::now();
        q.push_at(t0, 1);
        q.push_urgent(8);
        q.push_urgent(9);
        assert_eq!(q.pop(), Some(8));
        assert_eq!(q.take_urgent(), Some(9));
        assert_eq!(q.take_urgent(), None);
        // The urgent items did not start the clock of the one still queued, nor stop it.
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(30)), 30);
        assert_eq!(q.pop(), Some(1));
        q.sent();
        q.push_urgent(7);
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(90)), 0);
    }

    #[test]
    fn discarded_items_are_gone_and_no_longer_backlog() {
        let q = SendQueue::<u8>::default();
        let t0 = Instant::now();
        for (at, item) in [(0, 1), (10, 2), (20, 3), (30, 4)] {
            q.push_at(t0 + Duration::from_millis(at), item);
        }
        assert_eq!(q.pop(), Some(1));
        q.push_urgent(0);
        // The item being written is not in the queue any more, so it stays.
        assert_eq!(q.discard(|item| *item < 4), 3);
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(50)), 50);
        q.sent();
        assert_eq!(q.backlog_ms_at(t0 + Duration::from_millis(50)), 20);
        assert_eq!(q.pop(), Some(4));
    }

    #[test]
    fn close_wakes_a_waiting_writer_and_refuses_new_messages() {
        let q = Arc::new(SendQueue::<Vec<u8>>::default());
        let waiter = {
            let q = q.clone();
            std::thread::spawn(move || q.pop())
        };
        std::thread::sleep(Duration::from_millis(20));
        q.close();
        assert_eq!(waiter.join().unwrap(), None);
        q.push(vec![1]);
        q.push_urgent(vec![2]);
        assert_eq!(q.pop(), None);
        assert_eq!(q.backlog_ms(), 0);
        assert!(q.is_closed());
    }
}
