//! An encoder that compresses nothing: its frames are as long as real ones at
//! the same bitrate, and start with the mark of the picture they are of. It
//! answers key frame and recovery requests as the real one does.

use super::pictures::{self, Mark};
use super::world::World;
use crate::stage::{Counters, Encode, EncodedFrame, EncodedSink, EncoderSettings};
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

/// A frame that the encoder has finished and keeps back.
pub type HeldFrame = Box<dyn FnOnce() + Send>;

const MAGIC: &[u8; 4] = b"mark";
/// Every so many frames one asks to be confirmed.
const CONFIRM_EVERY: u64 = 8;
const LONGEST: usize = 200_000;

pub struct FakeEncoder {
    state: Mutex<State>,
    fails: bool,
    world: Arc<Mutex<World>>,
    counters: Arc<Counters>,
    sink: EncodedSink,
}

struct State {
    bitrate: u32,
    fps: u32,
    size: Option<(u32, u32)>,
    paused: bool,
    last: Option<(Mark, (u32, u32))>,
    keyframe_wanted: bool,
    recovery_wanted: bool,
    /// The viewer has confirmed a frame of this run of the encoder.
    confirmed: bool,
    frames: u64,
}

/// The mark and size of the picture a frame is of; `None` for a frame of
/// another encoder.
pub fn read(frame: &[u8]) -> Option<(Mark, (u32, u32))> {
    let rest = frame.strip_prefix(MAGIC)?;
    let mark = Mark::from_bytes(rest.get(..7)?.try_into().ok()?)?;
    let side = |at: usize| Some(u32::from_be_bytes(rest.get(at..at + 4)?.try_into().ok()?));
    Some((mark, (side(7)?, side(11)?)))
}

impl FakeEncoder {
    /// `fails`: takes pictures and makes nothing of them.
    pub fn new(settings: EncoderSettings, fails: bool, world: Arc<Mutex<World>>, sink: EncodedSink) -> FakeEncoder {
        let state = State {
            bitrate: settings.bitrate,
            fps: settings.fps,
            size: None,
            paused: false,
            last: None,
            keyframe_wanted: false,
            recovery_wanted: false,
            confirmed: false,
            frames: 0,
        };
        FakeEncoder { state: Mutex::new(state), fails, world, counters: Arc::default(), sink }
    }

    /// Whether this picture is one to drop. What was wanted stays wanted.
    fn drops(&self) -> bool {
        let mut world = self.world.lock().unwrap();
        let drops = world.drops > 0;
        world.drops -= u32::from(drops);
        drops
    }

    fn make(&self, state: &mut State, (mark, size): (Mark, (u32, u32)), capture_us: u64) {
        if self.fails {
            self.counters.failures.fetch_add(1, Relaxed);
            return;
        }
        if state.size.replace(size) != Some(size) {
            (state.keyframe_wanted, state.confirmed) = (true, false);
        }
        if self.drops() {
            self.counters.dropped.fetch_add(1, Relaxed);
            return;
        }
        let refreshed = state.recovery_wanted && state.confirmed && !state.keyframe_wanted;
        let keyframe = state.keyframe_wanted || (state.recovery_wanted && !refreshed);
        (state.keyframe_wanted, state.recovery_wanted) = (false, false);
        let mut data = MAGIC.to_vec();
        data.extend(mark.to_bytes());
        data.extend(size.0.to_be_bytes());
        data.extend(size.1.to_be_bytes());
        let usual = (state.bitrate / 8 / state.fps.max(1)) as usize;
        data.resize((if keyframe { usual * 3 } else { usual }).clamp(data.len(), LONGEST), mark.count as u8);
        let frame = EncodedFrame {
            width: size.0,
            height: size.1,
            capture_us,
            keyframe,
            refreshed,
            ltr_token: state.frames.is_multiple_of(CONFIRM_EVERY).then_some(state.frames as i64),
            parameter_sets: if keyframe { vec![vec![1], vec![2], vec![3]] } else { Vec::new() },
            data,
        };
        state.frames += 1;
        self.counters.produced.fetch_add(1, Relaxed);
        self.counters.bytes.fetch_add(frame.data.len() as u64, Relaxed);
        let mut world = self.world.lock().unwrap();
        match &mut world.held_frames {
            Some(held) => {
                let sink = self.sink.clone();
                held.push(Box::new(move || sink(frame)));
            }
            None => {
                drop(world);
                (self.sink)(frame);
            }
        }
    }
}

impl Encode for FakeEncoder {
    fn encode(&self, image: &CVPixelBuffer, capture_us: u64) {
        let mut state = self.state.lock().unwrap();
        let Some(mark) = pictures::read(image).filter(|_| !state.paused) else { return };
        let picture = (mark, (CVPixelBufferGetWidth(image) as u32, CVPixelBufferGetHeight(image) as u32));
        state.last = Some(picture);
        self.make(&mut state, picture, capture_us);
    }

    fn encode_again_if_requested(&self, capture_us: u64) {
        let mut state = self.state.lock().unwrap();
        if let Some(last) = state.last.filter(|_| state.keyframe_wanted || state.recovery_wanted) {
            self.make(&mut state, last, capture_us);
        }
    }

    fn forget_picture(&self) {
        self.state.lock().unwrap().last = None;
    }
    fn set_bitrate(&self, bitrate: u32) {
        self.state.lock().unwrap().bitrate = bitrate;
    }
    fn set_fps(&self, fps: u32) {
        self.state.lock().unwrap().fps = fps;
    }
    fn request_keyframe(&self) {
        self.state.lock().unwrap().keyframe_wanted = true;
    }
    fn request_recovery(&self) {
        self.state.lock().unwrap().recovery_wanted = true;
    }
    fn acknowledge(&self, _ltr_token: i64) {
        self.state.lock().unwrap().confirmed = true;
    }

    fn pause(&self) {
        let mut state = self.state.lock().unwrap();
        (state.paused, state.last, state.size) = (true, None, None);
    }
    fn resume(&self) {
        self.state.lock().unwrap().paused = false;
    }
    fn counters(&self) -> Arc<Counters> {
        self.counters.clone()
    }
}
