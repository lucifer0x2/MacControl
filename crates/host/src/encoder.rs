//! Hardware HEVC encoder: VideoToolbox with low-latency rate control.
//!
//! One frame in, at most one frame out. In this mode the rate controller keeps
//! to the bitrate by dropping frames (the output handler then gets no sample),
//! and that can hit a forced keyframe too, so a keyframe request stays pending
//! until a keyframe really comes out. A change of picture size starts a new
//! session, which begins with a keyframe and new parameter sets.
//!
//! Long-term references are on: now and then the encoder marks a frame with a
//! token, and once the viewer has confirmed that frame a lost frame can be
//! recovered from with a small frame made from it instead of a keyframe.

#[cfg(test)]
pub(crate) mod hw_support;
#[cfg(test)]
mod hw_tests;
mod options;
mod output;
mod request;
mod session;

use crate::cf;
use crate::log;
use crate::stage::Encode;
use block2::RcBlock;
use objc2_core_foundation::{CFNumber, CFRetained};
use objc2_core_media::{kCMTimeInvalid, CMSampleBuffer, CMTime};
use objc2_core_video::{CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_video_toolbox::{
    kVTCompressionPropertyKey_AverageBitRate, kVTCompressionPropertyKey_ExpectedFrameRate, VTEncodeInfoFlags,
};
use request::{Produced, Requests};
use session::{close, create_session, set, Session};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Without a new picture for this long the screen counts as still.
const STILL_AFTER: Duration = Duration::from_millis(100);

pub struct EncodedFrame {
    pub width: u32,
    pub height: u32,
    pub capture_us: u64,
    pub keyframe: bool,
    /// Made from a long-term reference the viewer confirmed, not from the
    /// frame before: it can be shown although earlier frames were lost.
    pub refreshed: bool,
    /// Set on a frame the encoder wants confirmed (see `Encoder::acknowledge`).
    pub ltr_token: Option<i64>,
    /// VPS, SPS and PPS; filled on keyframes only.
    pub parameter_sets: Vec<Vec<u8>>,
    /// One access unit as 4-byte-length-prefixed NAL units.
    pub data: Vec<u8>,
}

/// Called on a VideoToolbox thread for every frame the encoder produced.
pub type EncodedSink = Arc<dyn Fn(EncodedFrame) + Send + Sync>;

#[derive(Default)]
pub struct Counters {
    pub produced: AtomicU64,
    pub dropped: AtomicU64,
    pub bytes: AtomicU64,
    /// Pictures in a row that the encoder could not take, since the last frame
    /// that came out. Frames dropped to keep to the bitrate do not count.
    pub failures: AtomicU32,
}

/// A picture that is kept, so that a keyframe can be made while the screen is
/// still, for example.
#[derive(Clone)]
pub struct Picture(pub CFRetained<CVPixelBuffer>);
// SAFETY: a pixel buffer is immutable here and reference counted atomically.
unsafe impl Send for Picture {}

struct State {
    session: Option<Session>,
    bitrate: u32,
    fps: u32,
    last_picture: Option<(Picture, Instant)>,
    /// Tokens confirmed by the viewer and not yet passed to the encoder.
    confirmed: Vec<i64>,
    paused: bool,
}

pub struct Encoder {
    state: Mutex<State>,
    requests: Arc<Requests>,
    counters: Arc<Counters>,
    sink: EncodedSink,
    chroma_444: bool,
}

impl Encoder {
    pub fn new(bitrate: u32, fps: u32, chroma_444: bool, sink: EncodedSink) -> Encoder {
        let state = State { session: None, bitrate, fps, last_picture: None, confirmed: Vec::new(), paused: false };
        Encoder { state: Mutex::new(state), requests: Arc::default(), counters: Arc::default(), sink, chroma_444 }
    }
}

impl Encode for Encoder {
    fn counters(&self) -> Arc<Counters> {
        self.counters.clone()
    }

    fn request_keyframe(&self) {
        self.requests.want_keyframe();
    }

    /// Asks for a frame the viewer can show although it lost earlier ones.
    fn request_recovery(&self) {
        self.requests.want_recovery();
    }

    /// The viewer holds the frame that carried this token; the encoder may
    /// use it as the reference of a recovery frame from now on.
    fn acknowledge(&self, ltr_token: i64) {
        self.state.lock().unwrap().confirmed.push(ltr_token);
    }

    fn set_bitrate(&self, bitrate: u32) {
        let mut state = self.state.lock().unwrap();
        state.bitrate = bitrate;
        if let Some(session) = &state.session {
            // SAFETY: valid session and key.
            set(&session.vt, unsafe { kVTCompressionPropertyKey_AverageBitRate }, &CFNumber::new_i32(bitrate as i32));
        }
    }

    fn set_fps(&self, fps: u32) {
        let mut state = self.state.lock().unwrap();
        state.fps = fps;
        if let Some(session) = &state.session {
            // SAFETY: valid session and key.
            set(&session.vt, unsafe { kVTCompressionPropertyKey_ExpectedFrameRate }, &CFNumber::new_i32(fps as i32));
        }
    }

    fn forget_picture(&self) {
        self.state.lock().unwrap().last_picture = None;
    }

    /// Forgets the last picture and takes none until `resume`. What comes out
    /// then starts with a keyframe and new parameter sets.
    fn pause(&self) {
        let mut state = self.state.lock().unwrap();
        state.paused = true;
        state.last_picture = None;
        close(state.session.take());
    }

    fn resume(&self) {
        self.state.lock().unwrap().paused = false;
    }

    /// ScreenCaptureKit sends nothing while the screen is still, so a pending
    /// keyframe or recovery would wait for the next change. Call this
    /// regularly: it encodes the last picture again when one is wanted and
    /// nothing is moving.
    fn encode_again_if_requested(&self, capture_us: u64) {
        if !self.requests.pending() {
            return;
        }
        let state = self.state.lock().unwrap();
        let still = state.last_picture.clone().filter(|(_, at)| at.elapsed() >= STILL_AFTER);
        drop(state);
        if let Some((picture, _)) = still {
            self.encode(&picture.0, capture_us);
        }
    }

    /// Submits one picture. Called on the capture queue.
    fn encode(&self, image: &CVPixelBuffer, capture_us: u64) {
        let size = (CVPixelBufferGetWidth(image) as u32, CVPixelBufferGetHeight(image) as u32);
        let mut state = self.state.lock().unwrap();
        if state.paused {
            return;
        }
        state.last_picture = Some((Picture(image.into()), Instant::now()));
        if state.session.as_ref().is_none_or(|s| s.size != size) {
            close(state.session.take());
            match create_session(size, state.bitrate, state.fps, self.chroma_444) {
                Ok(vt) => state.session = Some(Session { vt, size }),
                Err(status) => {
                    log::warn(&format!("cannot create HEVC session {}x{}: {status}", size.0, size.1));
                    self.counters.failures.fetch_add(1, Relaxed);
                    return;
                }
            }
            log::info(&format!("encoder session {}x{} at {} bps, {} fps", size.0, size.1, state.bitrate, state.fps));
            // Tokens belong to the session that issued them.
            state.confirmed.clear();
            self.requests.new_session();
        }
        let force = self.requests.begin();
        let options = options::frame_options(force, &std::mem::take(&mut state.confirmed));
        let (requests, counters, sink) = (self.requests.clone(), self.counters.clone(), self.sink.clone());
        let output = RcBlock::new(move |status: i32, _flags: VTEncodeInfoFlags, sample: *mut CMSampleBuffer| {
            // SAFETY: the sample is valid for the duration of the handler, or null for a dropped frame.
            let frame = match (status, unsafe { sample.as_ref() }) {
                (0, Some(sample)) => output::read_frame(sample, size, capture_us),
                _ => None,
            };
            requests.finish(force, frame.as_ref().map(|f| Produced { keyframe: f.keyframe, refreshed: f.refreshed }));
            match frame {
                Some(frame) => {
                    counters.produced.fetch_add(1, Relaxed);
                    counters.failures.store(0, Relaxed);
                    counters.bytes.fetch_add(frame.data.len() as u64, Relaxed);
                    sink(frame);
                }
                None => {
                    counters.dropped.fetch_add(1, Relaxed);
                    if status != 0 {
                        counters.failures.fetch_add(1, Relaxed);
                    }
                }
            }
        });
        let session = state.session.as_ref().expect("session was just ensured");
        // SAFETY: the session is valid, the block is copied by VideoToolbox.
        let status = unsafe {
            session.vt.encode_frame_with_output_handler(
                image,
                CMTime::new(capture_us as i64, 1_000_000),
                kCMTimeInvalid,
                options.as_deref().map(cf::untyped),
                null_mut(),
                RcBlock::as_ptr(&output),
            )
        };
        if status != 0 {
            // For example an invalid session after sleep: start over on the next picture.
            log::warn(&format!("encode failed: {status}; recreating the session"));
            self.requests.finish(force, None);
            self.counters.failures.fetch_add(1, Relaxed);
            close(state.session.take());
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        close(self.state.lock().unwrap().session.take());
    }
}
