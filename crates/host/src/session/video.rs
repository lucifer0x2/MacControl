//! The video side of one picture: turns encoder output into what goes on the
//! wire, and answers what the viewer says about frames it missed. With views
//! there is one for every start of a view.

mod losses;

use super::outgoing::{Outgoing, Queue, Shipping};
use crate::encoder::{EncodedFrame, EncodedSink};
use macremote_proto::video::{key_body, FrameInfo, FrameKind, SentFrames};
use macremote_proto::Message;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
}

/// What is to be said about the first frame of a picture from `since_us` on,
/// right before that frame goes out.
struct Announcement {
    since_us: u64,
    tell: Box<dyn FnOnce(u32) + Send>,
}

#[derive(Default)]
struct Flow {
    paused: bool,
    announcement: Option<Announcement>,
    /// What came out of the encoder before the viewer was told that the view
    /// runs; `None` once it was.
    held: Option<Vec<Outgoing>>,
}

pub struct Video {
    queue: Arc<Queue>,
    pub shipping: Arc<Shipping>,
    pub counters: LossCounters,
    mode: VideoMode,
    /// With a stream per frame: the viewer asked to skip ahead and the frame
    /// that answers it has not come out of the encoder yet.
    awaiting_restart: AtomicBool,
    fps: Arc<AtomicU32>,
    epoch: Instant,
    next_number: AtomicU32,
    /// The newest key or recovery frame produced; -1 before the first.
    last_restart: AtomicI64,
    /// Held while a frame is numbered and queued, so that none slips past a pause.
    flow: Mutex<Flow>,
}

impl Video {
    pub fn new(
        queue: Arc<Queue>,
        mode: VideoMode,
        shipping: Arc<Shipping>,
        fps: Arc<AtomicU32>,
        epoch: Instant,
    ) -> Arc<Video> {
        let flow = Flow { held: shipping.key.map(|_| Vec::new()), ..Flow::default() };
        Arc::new(Video {
            queue,
            shipping,
            counters: LossCounters::default(),
            mode,
            awaiting_restart: AtomicBool::new(false),
            fps,
            epoch,
            next_number: AtomicU32::new(0),
            last_restart: AtomicI64::new(-1),
            flow: Mutex::new(flow),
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
        let mut flow = self.flow.lock().unwrap();
        if flow.paused {
            return;
        }
        self.shipping.counts.encoded();
        let number = self.next_number.fetch_add(1, Relaxed);
        if let Some(due) = flow.announcement.take_if(|due| frame.capture_us >= due.since_us) {
            (due.tell)(number);
        }
        let config = frame.keyframe.then(|| Message::VideoConfig {
            width: frame.width,
            height: frame.height,
            fps: self.fps.load(Relaxed) as u8,
            parameter_sets: frame.parameter_sets,
        });
        if self.mode == VideoMode::Stream {
            if let Some(config) = config {
                self.push_message(&mut flow, config, false);
            }
            let message = Message::VideoFrame {
                number,
                capture_us: frame.capture_us,
                keyframe: frame.keyframe,
                data: frame.data,
            };
            self.push_message(&mut flow, message, true);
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
                self.shipping.lane.abandon_below(number as u64);
            }
        } else if self.awaiting_restart.load(SeqCst) {
            // Built on frames the viewer will not get.
            self.shipping.unsent.fetch_add(1, Relaxed);
            return;
        }
        let chain = self.last_restart.load(SeqCst).max(0) as u32;
        let info = FrameInfo { number, chain, capture_us: frame.capture_us, kind, confirm: frame.ltr_token.is_some() };
        let body = match config {
            Some(config) => key_body(&config, &frame.data),
            None => frame.data,
        };
        self.push(&mut flow, Outgoing::Frame { of: self.shipping.clone(), info, token: frame.ltr_token, body });
    }

    fn push_message(&self, flow: &mut Flow, message: Message, frame: bool) {
        let message = match self.shipping.key {
            Some(key) => message.in_view(key),
            None => message,
        };
        self.push(flow, Outgoing::VideoMessage { of: self.shipping.clone(), frame, bytes: message.encode() });
    }

    fn push(&self, flow: &mut Flow, item: Outgoing) {
        match &mut flow.held {
            Some(held) => held.push(item),
            None => self.hand_on(item),
        }
    }

    /// The viewer has been told that the view runs, so frames may follow. Only
    /// with views: a single picture is never held.
    pub fn open(&self) {
        let mut flow = self.flow.lock().unwrap();
        for item in flow.held.take().into_iter().flatten() {
            self.hand_on(item);
        }
    }

    fn hand_on(&self, item: Outgoing) {
        match self.shipping.key {
            Some(key) => self.queue.push_for(key.view, item),
            None => self.queue.push(item),
        }
    }

    /// Calls `tell` with the number of the first frame of a picture from
    /// `since_us` on, before that frame is queued. Takes the place of what was
    /// to be told before and is not yet.
    pub fn announce(&self, since_us: u64, tell: impl FnOnce(u32) + Send + 'static) {
        self.flow.lock().unwrap().announcement = Some(Announcement { since_us, tell: Box::new(tell) });
    }

    /// From now on nothing the encoder makes goes out, and what is on its way
    /// is dropped where that is still possible. Returns the number the first
    /// frame after the pause will have.
    pub fn pause(&self) -> u32 {
        self.flow.lock().unwrap().paused = true;
        let first = self.next_number.load(Relaxed);
        self.shipping.lane.abandon_below(first as u64);
        self.discard(|_| true);
        // Nor is anything sent again, or built on what the viewer confirms late.
        *self.shipping.sent.lock().unwrap() = SentFrames::default();
        self.awaiting_restart.store(false, SeqCst);
        first
    }

    /// `pause` for good, and the frame that is just being sent stops as well.
    pub fn close(&self) {
        *self.flow.lock().unwrap() = Flow { paused: true, ..Flow::default() };
        self.shipping.close();
        self.discard(|_| true);
    }

    /// Takes what is picked of this picture's video out of the queue, and says
    /// how much that was.
    fn discard(&self, unwanted: impl Fn(&Outgoing) -> bool) -> usize {
        let ours = |item: &Outgoing| item.video_of().is_some_and(|of| Arc::ptr_eq(of, &self.shipping));
        self.queue.discard(|item| ours(item) && unwanted(item))
    }

    pub fn resume(&self) {
        self.flow.lock().unwrap().paused = false;
    }
}
