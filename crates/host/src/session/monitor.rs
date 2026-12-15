//! What each view of a session has done so far, for tests that have to prove
//! that one stands still while another goes on.

use macremote_proto::StopReason;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewState {
    /// The source is being looked up, or its capture has not begun yet.
    Starting,
    Running,
    /// The viewer is told so just now, or has been. Nothing is counted after it.
    Stopped(StopReason),
}

/// One view over all its generations, as it was when this was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewReport {
    pub view: u16,
    /// The newest generation, and how that one stands.
    pub generation: u32,
    pub state: ViewState,
    /// How often a capture was begun, restarts included.
    pub captures: u64,
    /// Pictures that came from them and were wanted.
    pub pictures: u64,
    /// Those of them that found no room, as the path was behind. The newest one
    /// is made up for later.
    pub skipped: u64,
    /// Frames that came out of the encoder and were wanted. A picture can be
    /// encoded more than once, as for a key frame while nothing moves.
    pub encoded: u64,
    /// Frames handed to the transport in full, and the bytes handed to it.
    pub frames: u64,
    pub bytes: u64,
    /// Its share of the bitrate, the last one if it has stopped.
    pub bitrate_bps: u64,
}

/// Given to `session::run_on` and read from any thread.
#[derive(Default)]
pub struct Monitor {
    views: Mutex<BTreeMap<u16, Arc<Counts>>>,
}

impl Monitor {
    /// `None` for a view that was never started.
    pub fn view(&self, view: u16) -> Option<ViewReport> {
        self.views.lock().unwrap().get(&view).map(|counts| counts.read(view))
    }

    pub fn views(&self) -> Vec<ViewReport> {
        self.views.lock().unwrap().iter().map(|(view, counts)| counts.read(*view)).collect()
    }

    /// The view starts with this generation.
    pub(super) fn start(&self, view: u16, generation: u32) -> Arc<Counts> {
        let counts = self.views.lock().unwrap().entry(view).or_default().clone();
        *counts.state.lock().unwrap() = Some((generation, ViewState::Starting));
        counts
    }
}

#[derive(Default)]
pub struct Counts {
    state: Mutex<Option<(u32, ViewState)>>,
    captures: AtomicU64,
    pictures: AtomicU64,
    skipped: AtomicU64,
    encoded: AtomicU64,
    frames: AtomicU64,
    bytes: AtomicU64,
    bitrate_bps: AtomicU64,
}

impl Counts {
    /// Unless the view has begun again since.
    pub fn stopped(&self, generation: u32, reason: StopReason) {
        if let Some((_, state)) = self.state.lock().unwrap().as_mut().filter(|(newest, _)| *newest <= generation) {
            *state = ViewState::Stopped(reason);
        }
    }

    pub fn set_bitrate(&self, bitrate_bps: u32) {
        self.bitrate_bps.store(bitrate_bps.into(), Relaxed);
    }
    pub fn set_state(&self, state: ViewState) {
        if let Some((_, now)) = self.state.lock().unwrap().as_mut() {
            *now = state;
        }
    }
    pub fn capture(&self) {
        self.captures.fetch_add(1, Relaxed);
    }
    pub fn picture(&self) {
        self.pictures.fetch_add(1, Relaxed);
    }
    pub fn skipped(&self) {
        self.skipped.fetch_add(1, Relaxed);
    }
    pub fn encoded(&self) {
        self.encoded.fetch_add(1, Relaxed);
    }
    pub fn submitted_frame(&self) {
        self.frames.fetch_add(1, Relaxed);
    }
    pub fn submitted_bytes(&self, bytes: usize) {
        self.bytes.fetch_add(bytes as u64, Relaxed);
    }
    /// Pictures so far, to see whether a capture gives any.
    pub fn pictures(&self) -> u64 {
        self.pictures.load(Relaxed)
    }

    fn read(&self, view: u16) -> ViewReport {
        let (generation, state) = self.state.lock().unwrap().unwrap_or((0, ViewState::Starting));
        ViewReport {
            view,
            generation,
            state,
            captures: self.captures.load(Relaxed),
            pictures: self.pictures.load(Relaxed),
            skipped: self.skipped.load(Relaxed),
            encoded: self.encoded.load(Relaxed),
            frames: self.frames.load(Relaxed),
            bytes: self.bytes.load(Relaxed),
            bitrate_bps: self.bitrate_bps.load(Relaxed),
        }
    }
}
