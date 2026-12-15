//! What waits for a view's decoder thread: the pictures of the one connection
//! there is, and in a session with views of the one generation of the view.
//! They are old news to the next one, so they go with it.
//!
//! Most pictures build on the one before, so none can be left out alone. When
//! the decoder falls behind, it jumps to the newest picture that needs none of
//! those before it; until there is one, they are decoded in order, late.

use crate::net::outbox::Outbox;
use macremote_proto::{Message, ViewKey};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

/// The decoder is behind once a picture has waited this long for it.
const BEHIND_AFTER: Duration = Duration::from_millis(300);
/// More than this means that the decoder stands still.
const MAX_BYTES: usize = 48 * 1024 * 1024;

pub struct Config {
    pub width: u32,
    pub height: u32,
    pub parameter_sets: Vec<Vec<u8>>,
}

/// One access unit for the decoder.
pub struct Picture {
    /// The host numbers the frames of a connection in order.
    pub number: u32,
    /// The format from this picture on; every key frame brings it.
    pub config: Option<Config>,
    pub capture_us: u64,
    pub keyframe: bool,
    /// A key or recovery frame: needs no picture that was not decoded yet.
    pub restarts: bool,
    pub data: Vec<u8>,
    /// The frame's number, when the host wants to hear that it was decoded.
    pub confirm: Option<u32>,
}

/// What the decoder thread has to do next.
pub enum Work {
    /// Take away the picture that is shown.
    Clear,
    Decode(Next),
    /// The view is closed for good.
    End,
}

/// The next picture to decode.
pub struct Next {
    /// The connection it came over. Who keeps it alive keeps its writer thread.
    pub host: Weak<Outbox>,
    /// Whose it is, in a session with views.
    pub view: Option<ViewKey>,
    pub picture: Picture,
    /// Pictures left out since the last one.
    pub skipped: u32,
    /// It has waited too long, and nothing after it can be decoded without it.
    pub behind: bool,
}

#[derive(Default)]
pub struct DecodeQueue {
    state: Mutex<State>,
    ready: Condvar,
}

#[derive(Default)]
struct State {
    host: Weak<Outbox>,
    /// Pictures of any other are late.
    view: Option<ViewKey>,
    waiting: VecDeque<(Instant, Picture)>,
    bytes: usize,
    skipped: u32,
    /// Pictures were thrown away: up to the next that restarts, what comes
    /// builds on them.
    broken: bool,
    paused: bool,
    /// The picture that is shown has to go before another one comes.
    clear: bool,
    /// The decoder was given a picture since the last one was taken away.
    shown: bool,
    /// Pictures of a lower number are from before a pause.
    first: u32,
    ended: bool,
}

impl DecodeQueue {
    /// From now on the pictures come over this connection, or are those of the
    /// view this outbox is for.
    pub fn open(&self, host: &Arc<Outbox>) {
        self.resume(host, 0);
    }

    /// The connection is over, and with it whatever still waits.
    pub fn close(&self) {
        self.replace(State::default());
    }

    /// What waits is dropped and the picture that is shown goes; none is taken
    /// before `resume`. The one being decoded goes as well once it is shown.
    pub fn pause(&self) {
        self.replace(State { paused: true, clear: true, ..State::default() });
    }

    /// Takes pictures again, from number `first` on.
    pub fn resume(&self, host: &Arc<Outbox>, first: u32) {
        self.replace(State { host: Arc::downgrade(host), view: host.view(), first, ..State::default() });
    }

    /// Like `pause`, for good: the decoder thread ends.
    pub fn end(&self) {
        self.replace(State { paused: true, clear: true, ended: true, ..State::default() });
    }

    /// After `close`: takes away the last picture, if there is one.
    pub fn clear_last(&self) {
        let mut state = self.state.lock().unwrap();
        state.clear |= state.shown;
        drop(state);
        self.ready.notify_one();
    }

    /// A picture that has to go still goes, whatever comes after it.
    fn replace(&self, next: State) {
        let mut state = self.state.lock().unwrap();
        let (clear, shown) = (state.clear || next.clear, state.shown);
        *state = State { clear, shown, ..next };
        drop(state);
        self.ready.notify_one();
    }

    /// `view` is whose picture it is, in a session with views.
    pub fn push(&self, view: Option<ViewKey>, picture: Picture) {
        let mut state = self.state.lock().unwrap();
        if state.paused || state.view != view || picture.number < state.first {
            return;
        }
        let overflowed = state.push(Instant::now(), picture);
        let host = if overflowed { state.host.upgrade() } else { None };
        drop(state);
        self.ready.notify_one();
        if let Some(host) = host {
            host.send(&Message::RequestKeyframe);
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.state.lock().unwrap().waiting.is_empty()
    }

    /// Blocks until there is something to do.
    pub fn next(&self) -> Work {
        let state = self.state.lock().unwrap();
        let idle = |state: &mut State| state.waiting.is_empty() && !state.clear && !state.ended;
        let mut state = self.ready.wait_while(state, idle).unwrap();
        if std::mem::take(&mut state.clear) {
            state.shown = false;
            return Work::Clear;
        }
        if state.ended {
            return Work::End;
        }
        state.shown = true;
        Work::Decode(state.take(Instant::now()).expect("waited for it"))
    }
}

impl State {
    /// Returns whether all that waited had to go, so that nothing can be
    /// decoded before a new key frame.
    fn push(&mut self, now: Instant, picture: Picture) -> bool {
        if self.broken && !picture.restarts {
            self.skipped += 1;
            return false;
        }
        self.broken = false;
        if self.bytes + picture.data.len() > MAX_BYTES {
            self.drop_first(self.waiting.len());
            if !picture.restarts {
                self.skipped += 1;
                self.broken = true;
                return true;
            }
        }
        self.bytes += picture.data.len();
        self.waiting.push_back((now, picture));
        false
    }

    fn take(&mut self, now: Instant) -> Option<Next> {
        if self.behind(now) {
            if let Some(newest) = self.waiting.iter().rposition(|(_, picture)| picture.restarts) {
                self.drop_first(newest);
            }
        }
        let behind = self.behind(now);
        let (_, picture) = self.waiting.pop_front()?;
        self.bytes -= picture.data.len();
        let skipped = std::mem::take(&mut self.skipped);
        Some(Next { host: self.host.clone(), view: self.view, picture, skipped, behind })
    }

    fn behind(&self, now: Instant) -> bool {
        self.waiting.front().is_some_and(|(since, _)| now.saturating_duration_since(*since) >= BEHIND_AFTER)
    }

    fn drop_first(&mut self, count: usize) {
        for (_, picture) in self.waiting.drain(..count) {
            self.bytes -= picture.data.len();
            self.skipped += 1;
        }
    }
}

#[cfg(test)]
mod tests;
