//! One picture from its source to the send queue: capture, encoder, numbering,
//! and what the viewer says about it. A session with views has one of these
//! for every view that runs, from its start to its stop; any other session has
//! exactly one.

mod ways_out;

use super::context::{name_of, Context};
use super::expected::Expected;
use super::outgoing::{Queue, Shipping};
use super::owed::Owed;
use super::picture::Picture;
use super::remote::Remote;
use super::report::Reporter;
use super::usage::Usage;
use super::video::{Video, VideoMode};
use super::window_side::WindowSide;
use crate::adapt::{Target, START_BITRATE};
use crate::log;
use crate::stage::{CaptureConfig, Encode, EncoderSettings, Identity, Shot, Subject};
use macremote_proto::ViewKey;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::Arc;
use std::thread::JoinHandle;
use ways_out::{backlog, output, own_thread};

/// With this much video unsent, new pictures are not encoded at all: the
/// frame rate falls instead of the delay growing.
const SKIP_BACKLOG_MS: u32 = 300;
/// A feedback interval with fewer frames than this says nothing about delay.
const MIN_FEEDBACK_FRAMES: u16 = 3;
const FPS_AT_START: u32 = 60;

pub struct Pipeline {
    /// `None` in a session without views.
    pub key: Option<ViewKey>,
    pub context: Arc<Context>,
    pub video: Arc<Video>,
    pub encoder: Arc<dyn Encode>,
    pub picture: Picture,
    pub remote: Arc<Remote>,
    /// Only for a window.
    pub window: Option<WindowSide>,
    /// `None` in a session without views, where a picture that finds no room is
    /// left out, as it always was.
    owed: Option<Arc<Owed>>,
    /// `None` until the size of the source is known.
    pub target: Option<Target>,
    fps: Arc<AtomicU32>,
    /// Where the frames wait: with the rest, or for a thread of their own.
    queue: Arc<Queue>,
    sending: Option<JoinHandle<()>>,
    usage: Usage,
    reporter: Reporter,
    last_delay: Option<u32>,
}

/// What one picture adds to `Signals`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen {
    pub delay_p50_ms: Option<u32>,
    pub backlog_ms: u32,
    pub used_bps: Option<u32>,
}

impl Pipeline {
    /// Captures nothing yet, see `Picture::find`.
    pub fn new(
        context: &Arc<Context>,
        key: Option<ViewKey>,
        window: Option<Identity>,
        remote: Arc<Remote>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Pipeline {
        let Context { stage, options, monitor, epoch, .. } = &**context;
        let (view, generation) = key.map_or((0, 0), |key| (key.view, key.generation));
        let counts = monitor.start(view, generation);
        let lane = context.frames.lane();
        // With views the one that has the focus goes first.
        lane.set_focused(key.is_none());
        let shipping = Arc::new(Shipping::new(key, lane, counts.clone(), *epoch));
        let (queue, sending) = match key {
            Some(_) if options.video == VideoMode::FrameStreams => own_thread(context),
            _ => (context.queue.clone(), None),
        };
        let fps = Arc::new(AtomicU32::new(FPS_AT_START));
        let video = Video::new(queue.clone(), options.video, shipping, fps.clone(), *epoch);
        let settings = EncoderSettings { bitrate: START_BITRATE, fps: FPS_AT_START, chroma_444: options.chroma_444 };
        let owed = key.map(|_| Arc::new(Owed::default()));
        let encoder = stage.encoder(settings, output(&video, owed.clone()));
        remote.attach(video.clone(), encoder.clone());
        let skipped = Arc::new(AtomicU64::new(0));
        let window = key.zip(window).map(|(key, window)| WindowSide::new(key, window, context.queue.clone()));
        let turns = (context.captures.clone(), view);

        let sink = {
            let (context, queue, encoder) = (context.clone(), queue.clone(), encoder.clone());
            let (skipped, expected) = (skipped.clone(), window.as_ref().map(|window| window.expected.clone()));
            let owed = owed.clone();
            move |shot: &Shot| {
                let encode = || {
                    counts.picture();
                    let room = backlog(&queue, key) <= SKIP_BACKLOG_MS;
                    match &owed {
                        Some(owed) => _ = owed.take(shot.image, encoder.as_ref(), || context.now_us(), room),
                        None if room => encoder.encode(shot.image, context.now_us()),
                        None => {}
                    }
                    if !room {
                        skipped.fetch_add(1, Relaxed);
                        counts.skipped();
                    }
                };
                match &expected {
                    Some(expected) => _ = expected.pass(context.now_ms(), shot, encode),
                    None => encode(),
                }
            }
        };
        let subject = window.as_ref().map_or(Subject::Display, |window| Subject::Window(window.identity));
        let picture = Picture::new(stage.clone(), subject, sink, wake, turns);
        let reporter = Reporter::new(context.now_ms(), encoder.counters(), skipped, video.clone());
        Pipeline {
            key,
            context: context.clone(),
            video,
            encoder,
            picture,
            remote,
            window,
            owed,
            target: None,
            fps,
            queue,
            sending,
            usage: Usage::default(),
            reporter,
            last_delay: None,
        }
    }

    pub fn name(&self) -> String {
        name_of(self.key)
    }

    fn config(&self, target: &Target) -> CaptureConfig {
        let Target { width, height, fps, .. } = *target;
        CaptureConfig { width, height, fps, bgra: self.context.options.chroma_444 }
    }

    /// Starts the capture that `Picture` has found the source of.
    pub fn begin(&mut self, target: Target) {
        self.take(target);
        // From before the capture can hand on its first picture, which may come
        // before the session hears that it has begun.
        if let Some(expected) = self.expected() {
            expected.begun(self.context.now_ms());
        }
        self.video.shipping.counts.capture();
        self.picture.begin(self.config(&target));
    }

    /// Runs at `target` from now on.
    pub fn apply(&mut self, target: Target) {
        let Some(before) = self.target.filter(|before| *before != target) else { return };
        let size = |of: &Target| (of.width, of.height, of.fps);
        self.take(target);
        if size(&before) != size(&target) {
            log::info(&format!(
                "{}rung change: {}x{}@{} -> {}x{}@{} at {} bps",
                self.name(),
                before.width,
                before.height,
                before.fps,
                target.width,
                target.height,
                target.fps,
                target.bitrate_bps
            ));
            self.picture.reconfigure(self.config(&target));
        }
    }

    fn take(&mut self, target: Target) {
        let before = self.target.replace(target);
        if before.is_none_or(|before| before.bitrate_bps != target.bitrate_bps) {
            self.encoder.set_bitrate(target.bitrate_bps);
            self.video.shipping.counts.set_bitrate(target.bitrate_bps);
        }
        if before.is_none_or(|before| before.fps != target.fps) {
            self.fps.store(target.fps, Relaxed);
            self.encoder.set_fps(target.fps);
        }
        if let (Some(window), Some(owed)) = (&self.window, &self.owed) {
            if before.is_none_or(|before| (before.width, before.height) != (target.width, target.height)) {
                window.take_pixels(self.context.now_ms(), (target.width, target.height), owed);
            }
        }
    }

    /// The window has another size: `target` is made for it.
    pub fn apply_size(&mut self, target: Target) {
        if let (Some(window), Some(owed)) = (&mut self.window, &self.owed) {
            let (pixels, epoch) = ((target.width, target.height), self.context.epoch);
            window.take_size(pixels, &self.video, self.encoder.as_ref(), owed, epoch);
        }
        match self.target {
            // Also with the same number of pixels: only then does the capture
            // show the window at once, however still it is.
            Some(before) if before == target => self.picture.reconfigure(self.config(&target)),
            _ => self.apply(target),
        }
    }

    pub fn expected(&self) -> Option<&Expected> {
        self.window.as_ref().map(|window| window.expected.as_ref())
    }

    /// Passes on what the viewer asked the encoder for, and makes up for a
    /// picture that is still missing.
    pub fn serve_requests(&mut self) {
        if self.remote.keyframe_wanted.swap(false, SeqCst) {
            self.encoder.request_keyframe();
        }
        let now_us = self.context.now_us();
        match &self.owed {
            Some(owed) => owed.settle(self.encoder.as_ref(), now_us, self.backlog_ms() <= SKIP_BACKLOG_MS),
            None => self.encoder.encode_again_if_requested(now_us),
        }
    }

    pub fn backlog_ms(&self) -> u32 {
        backlog(&self.queue, self.key)
    }

    /// How it went since the last call.
    pub fn look_back(&mut self, now_ms: u64) -> Seen {
        let feedback = self.remote.feedback.lock().unwrap().take().filter(|f| f.frames >= MIN_FEEDBACK_FRAMES);
        let delay_p50_ms = feedback.map(|f| f.delay_p50_ms as u32);
        self.last_delay = delay_p50_ms.or(self.last_delay);
        let used_bps = self.usage.push(now_ms, self.encoder.counters().bytes.load(Relaxed));
        let seen = Seen { delay_p50_ms, backlog_ms: self.backlog_ms(), used_bps };
        if self.context.options.verbose {
            log::info(&format!(
                "{}feedback {feedback:?} backlog {} ms, encoder output {:?} bps",
                self.name(),
                seen.backlog_ms,
                seen.used_bps
            ));
        }
        seen
    }

    /// What was measured until now says nothing about what comes.
    pub fn forget_measurements(&mut self) {
        (self.usage, self.last_delay) = (Usage::default(), None);
        *self.remote.feedback.lock().unwrap() = None;
    }

    /// The log line for the time since the last call; `None` before there is
    /// anything to say.
    pub fn report(&mut self, now_ms: u64) -> Option<String> {
        let (target, backlog) = (self.target?, self.backlog_ms());
        Some(self.name() + &self.reporter.line(now_ms, &target, backlog, self.last_delay.take()))
    }

    /// Ends all of it. Once this returns nothing of this picture leaves any
    /// more, whatever the capture and the encoder still come up with.
    pub fn close(mut self) {
        self.remote.detach();
        self.picture.stop();
        self.video.close();
        // What went with the messages, as the icon does.
        let shipping = &self.video.shipping;
        self.context.queue.discard(|item| item.video_of().is_some_and(|of| Arc::ptr_eq(of, shipping)));
        self.encoder.pause();
        if let Some(sending) = self.sending.take() {
            self.queue.close();
            let _ = sending.join();
        }
    }
}
