//! What waits for the decoder thread: the pictures of the one connection there
//! is. They are old news to the next one, so they go with it.
//!
//! Most pictures build on the one before, so none can be left out alone. When
//! the decoder falls behind, it jumps to the newest picture that needs none of
//! those before it; until there is one, they are decoded in order, late.

use crate::net::outbox::Outbox;
use macremote_proto::Message;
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
}

/// The next picture to decode.
pub struct Next {
    /// The connection it came over. Who keeps it alive keeps its writer thread.
    pub host: Weak<Outbox>,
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
    waiting: VecDeque<(Instant, Picture)>,
    bytes: usize,
    skipped: u32,
    /// Pictures were thrown away: up to the next that restarts, what comes
    /// builds on them.
    broken: bool,
    paused: bool,
    /// The picture that is shown has to go before another one comes.
    clear: bool,
    /// Pictures of a lower number are from before a pause.
    first: u32,
}

impl DecodeQueue {
    /// From now on the pictures come over this connection.
    pub fn open(&self, host: &Arc<Outbox>) {
        *self.state.lock().unwrap() = State { host: Arc::downgrade(host), ..State::default() };
    }

    /// The connection is over, and with it whatever still waits.
    pub fn close(&self) {
        *self.state.lock().unwrap() = State::default();
    }

    /// What waits is dropped and the picture that is shown goes; none is taken
    /// before `resume`. The one being decoded goes as well once it is shown.
    pub fn pause(&self) {
        *self.state.lock().unwrap() = State { paused: true, clear: true, ..State::default() };
        self.ready.notify_one();
    }

    /// Takes pictures again, from number `first` on.
    pub fn resume(&self, host: &Arc<Outbox>, first: u32) {
        let mut state = self.state.lock().unwrap();
        let clear = state.clear;
        *state = State { host: Arc::downgrade(host), first, clear, ..State::default() };
    }

    pub fn push(&self, picture: Picture) {
        let mut state = self.state.lock().unwrap();
        if state.paused || picture.number < state.first {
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

    /// Blocks until there is something to do.
    pub fn next(&self) -> Work {
        let state = self.state.lock().unwrap();
        let mut state = self.ready.wait_while(state, |state| state.waiting.is_empty() && !state.clear).unwrap();
        if std::mem::take(&mut state.clear) {
            return Work::Clear;
        }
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
        Some(Next { host: self.host.clone(), picture, skipped: std::mem::take(&mut self.skipped), behind })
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
mod tests {
    use super::*;

    const MOMENT: Duration = Duration::from_millis(16);

    /// Its number doubles as its capture time.
    fn picture(number: u64, restarts: bool, len: usize) -> Picture {
        let data = vec![0; len];
        Picture {
            number: number as u32,
            config: None,
            capture_us: number,
            keyframe: false,
            restarts,
            data,
            confirm: None,
        }
    }

    fn taken(state: &mut State, now: Instant) -> Option<(u64, u32, bool)> {
        state.take(now).map(|next| (next.picture.capture_us, next.skipped, next.behind))
    }

    #[test]
    fn a_decoder_that_keeps_up_gets_every_picture() {
        let (mut state, start) = (State::default(), Instant::now());
        for number in 0..3 {
            assert!(!state.push(start, picture(number, number == 2, 10)));
        }
        for number in 0..3 {
            assert_eq!(taken(&mut state, start + MOMENT), Some((number, 0, false)));
        }
        assert_eq!((taken(&mut state, start), state.bytes), (None, 0));
    }

    #[test]
    fn one_that_is_behind_jumps_to_the_newest_picture_that_needs_no_other() {
        let (mut state, start) = (State::default(), Instant::now());
        for number in 0..8u64 {
            state.push(start + MOMENT * number as u32, picture(number, matches!(number, 2 | 5), 10));
        }
        let now = start + BEHIND_AFTER;
        assert_eq!(taken(&mut state, now), Some((5, 5, false)));
        assert_eq!(taken(&mut state, now), Some((6, 0, false)), "what follows it builds on it");
        assert_eq!(state.bytes, 10);
    }

    #[test]
    fn without_such_a_picture_none_is_left_out() {
        let (mut state, start) = (State::default(), Instant::now());
        state.push(start, picture(0, false, 10));
        state.push(start + MOMENT, picture(1, false, 10));
        assert_eq!(taken(&mut state, start + BEHIND_AFTER), Some((0, 0, true)));
        assert_eq!(taken(&mut state, start + BEHIND_AFTER), Some((1, 0, false)));
    }

    #[test]
    fn a_decoder_that_stands_still_does_not_fill_the_memory() {
        let (mut state, start) = (State::default(), Instant::now());
        let third = MAX_BYTES / 3;
        for number in 0..3 {
            assert!(!state.push(start, picture(number, false, third)));
        }
        assert!(state.push(start, picture(3, false, third)), "a key frame is needed now");
        assert_eq!((state.waiting.len(), state.bytes), (0, 0));
        assert!(!state.push(start, picture(4, false, 10)), "asked for once");
        assert!(!state.push(start, picture(5, true, third)));
        assert!(!state.push(start, picture(6, false, 10)));
        assert_eq!(taken(&mut state, start), Some((5, 5, false)));
        assert_eq!(taken(&mut state, start), Some((6, 0, false)));
    }

    #[test]
    fn a_picture_too_many_that_needs_no_other_takes_the_place_of_the_rest() {
        let (mut state, start) = (State::default(), Instant::now());
        state.push(start, picture(0, false, MAX_BYTES));
        assert!(!state.push(start, picture(1, true, 10)));
        assert_eq!(taken(&mut state, start), Some((1, 1, false)));
    }
}
