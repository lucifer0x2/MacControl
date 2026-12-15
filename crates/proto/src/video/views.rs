//! The viewer's side of video on a stream per frame when the connection
//! carries several views: finds out whose each stream is and gives every view
//! a `Sequencer` of its own, so that one that is behind or broken does not
//! touch the others.
//!
//! Streams are named by their index in the whole connection throughout, as the
//! transport reports them. A stream of a view that does not run, or of another
//! generation than the one that does, is stopped as soon as its prefix tells.
//!
//! Pure logic, like `Sequencer`.

mod router;

use super::assembler::{Frame, Timing};
use super::sequencer::{Sequencer, Step};
use crate::view::Generations;
use crate::ViewKey;
use router::{Routed, Router};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewStep {
    /// The view's next frame for its decoder.
    Frame(ViewKey, Frame),
    /// Send `Message::Recover` about this view.
    Recover { key: ViewKey, from: u32 },
    /// Stop receiving this stream: nobody wants the rest of it.
    Stop { stream: u64 },
}

pub struct ViewFrames {
    timing: Timing,
    router: Router,
    generations: Generations,
    running: BTreeMap<ViewKey, Sequencer>,
    /// Streams to stop, noted since the last poll.
    stops: Vec<u64>,
}

impl ViewFrames {
    pub fn new(timing: Timing) -> ViewFrames {
        ViewFrames {
            timing,
            router: Router::default(),
            generations: Generations::default(),
            running: BTreeMap::new(),
            stops: Vec::new(),
        }
    }

    /// Takes in this view from now on, and no older generation of it. Call it
    /// before `StartView` is sent, or the first frames can come too early and
    /// are dropped. Does nothing for a generation the view has had already.
    pub fn start(&mut self, key: ViewKey) {
        let before = self.generations.current(key.view);
        if self.generations.start(key) {
            self.let_go(before);
            self.running.insert(key, Sequencer::new(self.timing));
        }
    }

    /// Takes in nothing more of this generation or an older one. No frame of
    /// them comes out of `poll` after this.
    pub fn stop(&mut self, key: ViewKey) {
        let stopped = self.generations.stop(key);
        self.let_go(stopped);
    }

    fn let_go(&mut self, key: Option<ViewKey>) {
        let Some(key) = key else { return };
        self.running.remove(&key);
        self.stops.extend(self.router.forget_view(key));
    }

    /// The waits to go by from now on, as the path's round-trip time changes.
    pub fn set_timing(&mut self, timing: Timing) {
        self.timing = timing;
        self.running.values_mut().for_each(|sequencer| sequencer.set_timing(timing));
    }

    /// Frames of this view passed over since the last call.
    pub fn take_lost(&mut self, key: ViewKey) -> u32 {
        self.running.get_mut(&key).map_or(0, Sequencer::take_lost)
    }

    /// For traces: where a view stands.
    pub fn describe(&self, key: ViewKey, now_ms: u64) -> String {
        let state = self.running.get(&key).map(|sequencer| sequencer.describe(now_ms));
        format!("view {key} {} unclaimed {:?}", state.unwrap_or("stopped".into()), self.router.oldest_unclaimed())
    }

    /// The transport reports a new stream. It reports them in order.
    pub fn on_stream(&mut self, stream: u64) {
        self.router.on_stream(stream);
    }

    /// The next bytes of a stream.
    pub fn on_data(&mut self, now_ms: u64, stream: u64, bytes: &[u8]) {
        let (key, bytes) = match self.router.on_data(stream, bytes) {
            Routed::Nobody => return,
            Routed::More(key, bytes) => (key, bytes),
            Routed::Claimed(key, bytes) => {
                let Some(sequencer) = self.running.get_mut(&key) else {
                    self.router.forget(stream);
                    self.stops.push(stream);
                    return;
                };
                sequencer.on_stream(now_ms, stream);
                (key, bytes)
            }
        };
        if let Some(sequencer) = self.running.get_mut(&key) {
            sequencer.on_data(now_ms, stream, bytes);
        }
    }

    /// A stream ended after its last byte.
    pub fn on_end(&mut self, stream: u64) {
        if let Some(sequencer) = self.claimant(stream) {
            sequencer.on_end(stream);
        }
    }

    /// The host abandoned a stream. If that was before anyone knew whose it
    /// was, its view notices the gap by the frame after it.
    pub fn on_reset(&mut self, stream: u64) {
        if let Some(sequencer) = self.claimant(stream) {
            sequencer.on_reset(stream);
        }
    }

    fn claimant(&mut self, stream: u64) -> Option<&mut Sequencer> {
        let key = self.router.forget(stream)?;
        self.running.get_mut(&key)
    }

    /// Whether time alone can give `poll` something to do. While it cannot,
    /// `poll` need not be called before the next event.
    pub fn waiting(&self) -> bool {
        self.running.values().any(Sequencer::waiting)
    }

    /// What to do now, for all views. Call after every event, `start` and
    /// `stop` included, and, while `waiting`, every few milliseconds.
    pub fn poll(&mut self, now_ms: u64) -> Vec<ViewStep> {
        let unclaimed = self.router.oldest_unclaimed();
        let mut steps = Vec::new();
        for (key, sequencer) in &mut self.running {
            for step in sequencer.poll_among(now_ms, unclaimed) {
                match step {
                    Step::Frame(frame) => steps.push(ViewStep::Frame(*key, frame)),
                    Step::Recover { from } => steps.push(ViewStep::Recover { key: *key, from }),
                    Step::Stop { stream } => self.stops.push(stream),
                }
            }
        }
        for stream in self.stops.drain(..) {
            // The transport says nothing more about a stream once it is stopped.
            self.router.forget(stream);
            steps.push(ViewStep::Stop { stream });
        }
        steps
    }
}

#[cfg(test)]
mod mixed_tests;
#[cfg(test)]
mod tests;
