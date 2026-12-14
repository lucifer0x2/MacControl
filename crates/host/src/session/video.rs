//! The video side of a session: turns encoder output into what goes on the
//! wire, and answers what the viewer says about frames it missed.

use super::outgoing::{Outgoing, Queue};
use crate::encoder::{EncodedFrame, EncodedSink};
use macremote_proto::video::{key_body, FrameInfo, FrameKind, SentFrames};
use macremote_proto::Message;
use macremote_transport::FrameStreams;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A key or recovery frame is sent again as a whole only if it left this long
/// ago: before that, the viewer's request most likely crossed it on the way.
const RESEND_RESTART_AFTER_MS: u64 = 60;

/// How video frames travel to the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMode {
    /// As messages on the connection's one ordered stream.
    Stream,
    /// Cut into datagrams, with resending of our own.
    Datagrams,
    /// Each on a stream of its own: QUIC resends, frames do not wait for
    /// each other, and the viewer can have the host skip ahead.
    FrameStreams,
}

impl VideoMode {
    pub fn describe(self) -> &'static str {
        match self {
            VideoMode::Stream => "a stream",
            VideoMode::Datagrams => "datagrams",
            VideoMode::FrameStreams => "a stream per frame",
        }
    }
}

/// What the session's log line says about losses.
#[derive(Default)]
pub struct LossCounters {
    /// Frames the viewer reported it could not show.
    pub lost: AtomicU64,
    /// Frames the viewer could show only after fragments were sent again.
    pub repaired: AtomicU64,
    pub fragments_resent: AtomicU64,
    /// Times the encoder was asked for a recovery frame.
    pub recoveries: AtomicU64,
    /// Frames the encoder produced that were not sent, or not to their end,
    /// because the viewer had given up what they build on.
    pub unsent: AtomicU64,
}

pub struct Video {
    queue: Arc<Queue>,
    pub sent: Arc<Mutex<SentFrames>>,
    pub counters: LossCounters,
    pub mode: VideoMode,
    frames: FrameStreams,
    /// With a stream per frame: the viewer asked to skip ahead and the frame
    /// that answers it has not come out of the encoder yet.
    awaiting_restart: AtomicBool,
    fps: Arc<AtomicU32>,
    epoch: Instant,
    next_number: AtomicU32,
    /// The newest key or recovery frame produced; -1 before the first.
    last_restart: AtomicI64,
    /// Held while a frame is numbered and queued, so that none slips past a pause.
    paused: Mutex<bool>,
}

impl Video {
    pub fn new(
        queue: Arc<Queue>,
        mode: VideoMode,
        frames: FrameStreams,
        fps: Arc<AtomicU32>,
        epoch: Instant,
    ) -> Arc<Video> {
        Arc::new(Video {
            queue,
            sent: Arc::default(),
            counters: LossCounters::default(),
            mode,
            frames,
            awaiting_restart: AtomicBool::new(false),
            fps,
            epoch,
            next_number: AtomicU32::new(0),
            last_restart: AtomicI64::new(-1),
            paused: Mutex::new(false),
        })
    }

    pub fn sink(self: &Arc<Self>) -> EncodedSink {
        let video = self.clone();
        Arc::new(move |frame| video.on_encoded(frame))
    }

    /// Called on a VideoToolbox thread, one frame after the other. Every key
    /// frame travels with a `VideoConfig`, so the viewer can start decoding
    /// at any key frame.
    fn on_encoded(&self, frame: EncodedFrame) {
        let paused = self.paused.lock().unwrap();
        if *paused {
            return;
        }
        let number = self.next_number.fetch_add(1, Relaxed);
        let config = frame.keyframe.then(|| Message::VideoConfig {
            width: frame.width,
            height: frame.height,
            fps: self.fps.load(Relaxed) as u8,
            parameter_sets: frame.parameter_sets,
        });
        if self.mode == VideoMode::Stream {
            if let Some(config) = config {
                self.queue.push(Outgoing::VideoMessage(config.encode()));
            }
            let message = Message::VideoFrame {
                number,
                capture_us: frame.capture_us,
                keyframe: frame.keyframe,
                data: frame.data,
            };
            self.queue.push(Outgoing::VideoMessage(message.encode()));
            return;
        }
        let kind = match (frame.keyframe, frame.refreshed) {
            (true, _) => FrameKind::Key,
            (false, true) => FrameKind::Recovery,
            (false, false) => FrameKind::Delta,
        };
        if kind != FrameKind::Delta {
            self.last_restart.store(number as i64, SeqCst);
            if self.awaiting_restart.swap(false, SeqCst) {
                self.frames.abandon_below(number as u64);
            }
        } else if self.awaiting_restart.load(SeqCst) {
            // Built on frames the viewer will not get.
            self.counters.unsent.fetch_add(1, Relaxed);
            return;
        }
        let chain = self.last_restart.load(SeqCst).max(0) as u32;
        let info = FrameInfo { number, chain, capture_us: frame.capture_us, kind, confirm: frame.ltr_token.is_some() };
        let body = match config {
            Some(config) => key_body(&config, &frame.data),
            None => frame.data,
        };
        self.queue.push(Outgoing::Frame { info, token: frame.ltr_token, body });
    }

    /// From now on nothing the encoder makes goes out, and what is on its way
    /// is dropped where that is still possible. Returns the number the first
    /// frame after the pause will have.
    pub fn pause(&self) -> u32 {
        *self.paused.lock().unwrap() = true;
        let first = self.next_number.load(Relaxed);
        self.frames.abandon_below(first as u64);
        self.queue.discard(Outgoing::is_video);
        // Nor is anything sent again, or built on what the viewer confirms late.
        *self.sent.lock().unwrap() = SentFrames::default();
        self.awaiting_restart.store(false, SeqCst);
        first
    }

    pub fn resume(&self) {
        *self.paused.lock().unwrap() = false;
    }

    /// The viewer asked for fragments again.
    pub fn resend(&self, frame: u32, fragments: &[u16]) {
        let again = self.sent.lock().unwrap().fragments(frame, fragments);
        if !again.is_empty() {
            self.counters.fragments_resent.fetch_add(again.len() as u64, Relaxed);
            self.queue.push_urgent(Outgoing::Fragments(again));
        }
    }

    /// The encoder's token for a frame the viewer confirmed.
    pub fn confirmed(&self, frame: u32) -> Option<i64> {
        self.sent.lock().unwrap().token(frame)
    }

    /// The viewer needs a key or recovery frame numbered `from` or above.
    /// Returns whether the encoder has to make one: not when one is already
    /// on its way, and one that left a while ago is sent again instead.
    pub fn needs_recovery(&self, from: u32) -> bool {
        let last_restart = self.last_restart.load(SeqCst);
        if last_restart < 0 {
            return false; // nothing was encoded yet, and the first frame is a key frame
        }
        if self.mode == VideoMode::FrameStreams {
            return self.skip_ahead(from, last_restart as u32);
        }
        if last_restart < from as i64 {
            self.counters.recoveries.fetch_add(1, Relaxed);
            return true;
        }
        let now_ms = self.epoch.elapsed().as_millis() as u64;
        let restart = self.sent.lock().unwrap().restart_from(from);
        if let Some((number, sent_ms)) = restart {
            if now_ms.saturating_sub(sent_ms) >= RESEND_RESTART_AFTER_MS {
                self.resend(number, &[]);
            }
        }
        false
    }

    /// With a stream per frame, where the transport does the resending: the
    /// frames the viewer no longer waits for stop being sent, those in the
    /// queue and those on their way, so that the frame it does wait for
    /// finds the path free. Returns whether the encoder has to make that frame.
    fn skip_ahead(&self, from: u32, last_restart: u32) -> bool {
        let wanted = last_restart < from;
        if wanted {
            // From here on delta frames are held back, see `on_encoded`.
            self.awaiting_restart.store(true, SeqCst);
            self.counters.recoveries.fetch_add(1, Relaxed);
        }
        // Everything before the key or recovery frame that is on its way, or
        // everything so far when that frame is still to be made.
        let below = if wanted { self.next_number.load(Relaxed) } else { last_restart };
        self.frames.abandon_below(below as u64);
        let stale = |item: &Outgoing| matches!(item, Outgoing::Frame { info, .. } if info.number < below);
        self.counters.unsent.fetch_add(self.queue.discard(stale) as u64, Relaxed);
        wanted
    }
}
