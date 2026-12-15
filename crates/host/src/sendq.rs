//! What waits for the writer thread, with the age of the oldest item as the
//! host's own congestion signal. Next to the queue there is an urgent lane
//! for what the viewer is already waiting for; it is served first and does
//! not count as backlog.
//!
//! With several views their video shares the queue. What belongs to no view
//! then goes first, then the view with the focus, and the others when there is
//! nothing of that or when they have waited too long. Within a view, and as
//! long as nothing belongs to one, the order stays.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// An item of a view without the focus that is older than this goes before
/// the focused view's, so that a path that is full never shuts one out.
const PATIENCE: Duration = Duration::from_millis(250);

struct Item<T> {
    queued: Instant,
    view: Option<u16>,
    what: T,
}

struct State<T> {
    items: VecDeque<Item<T>>,
    urgent: VecDeque<T>,
    /// When the item now being written was queued, and whose it is.
    writing: Option<(Instant, Option<u16>)>,
    focused: Option<u16>,
    closed: bool,
}

pub struct SendQueue<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

impl<T> Default for SendQueue<T> {
    fn default() -> Self {
        let state =
            State { items: VecDeque::new(), urgent: VecDeque::new(), writing: None, focused: None, closed: false };
        SendQueue { state: Mutex::new(state), ready: Condvar::new() }
    }
}

impl<T> State<T> {
    /// The item whose turn it is.
    fn next(&self, now: Instant) -> Option<usize> {
        let first = |wanted: &dyn Fn(&Item<T>) -> bool| self.items.iter().position(wanted);
        let waits = |item: &Item<T>| now.saturating_duration_since(item.queued) >= PATIENCE;
        first(&|item| item.view.is_none())
            .or_else(|| first(&|item| item.view != self.focused && waits(item)))
            .or_else(|| first(&|item| item.view == self.focused))
            .or_else(|| first(&|_| true))
    }
}

impl<T> SendQueue<T> {
    /// For what belongs to no view.
    pub fn push(&self, item: T) {
        self.push_at(Instant::now(), None, item);
    }

    /// For the video of a view in a session that can have several.
    pub fn push_for(&self, view: u16, item: T) {
        self.push_at(Instant::now(), Some(view), item);
    }

    fn push_at(&self, queued: Instant, view: Option<u16>, what: T) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            state.items.push_back(Item { queued, view, what });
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

    /// Whose video goes first from now on.
    pub fn focus(&self, view: Option<u16>) {
        self.state.lock().unwrap().focused = view;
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
            if let Some(item) = state.next(Instant::now()).and_then(|index| state.items.remove(index)) {
                state.writing = Some((item.queued, item.view));
                return Some(item.what);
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
        state.items.retain(|item| !unwanted(&item.what));
        state.urgent.retain(|item| !unwanted(item));
        before - state.items.len() - state.urgent.len()
    }

    /// The item returned by the last `pop` has been handed to the transport.
    pub fn sent(&self) {
        self.state.lock().unwrap().writing = None;
    }

    /// How many items wait that belong to no view.
    pub fn messages(&self) -> usize {
        self.state.lock().unwrap().items.iter().filter(|item| item.view.is_none()).count()
    }

    /// How long the oldest queued item that has not been written has waited.
    pub fn backlog_ms(&self) -> u32 {
        self.backlog_ms_at(Instant::now())
    }

    fn backlog_ms_at(&self, now: Instant) -> u32 {
        self.oldest(now, |_| true)
    }

    /// `backlog_ms` of one view's items alone.
    pub fn backlog_ms_of(&self, view: u16) -> u32 {
        self.oldest(Instant::now(), |whose| whose == Some(view))
    }

    fn oldest(&self, now: Instant, counts: impl Fn(Option<u16>) -> bool) -> u32 {
        let state = self.state.lock().unwrap();
        let waiting = state.items.iter().map(|item| (item.queued, item.view));
        let oldest = state.writing.into_iter().chain(waiting).filter(|(_, view)| counts(*view)).map(|(at, _)| at).min();
        oldest.map_or(0, |at| now.saturating_duration_since(at).as_millis() as u32)
    }

    pub fn close(&self) {
        let mut state = self.state.lock().unwrap();
        state.closed = true;
        state.items.clear();
        state.urgent.clear();
        state.writing = None;
        self.ready.notify_all();
    }

    #[cfg(test)]
    fn is_closed(&self) -> bool {
        self.state.lock().unwrap().closed
    }
}

#[cfg(test)]
mod tests;
