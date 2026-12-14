//! One viewer connection: capture -> encoder -> send queue -> transport, with the
//! adaptation loop deciding bitrate, size and frame rate.

mod clipboard;
mod coming;
mod io;
mod outgoing;
mod picture;
mod report;
mod standby;
mod typing;
mod usage;
mod user_side;
mod video;

use crate::adapt::{Controller, Signals, Target};
use crate::capture::{Capture, CaptureConfig};
use crate::encoder::Encoder;
use crate::power::{self, Awake};
use crate::{display, lock, log};
use io::{Inbox, Threads};
use macremote_proto::{Message, PROTOCOL_VERSION};
use macremote_transport::Connection;
use outgoing::{Outgoing, Queue};
use picture::Picture;
use report::Reporter;
use standby::Ask;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use usage::Usage;
use video::Video;
pub use video::VideoMode;

const TICK: Duration = Duration::from_millis(50);
const ADAPT_EVERY_MS: u64 = 250;
const STATE_EVERY_MS: u64 = 1_000;
const LOG_EVERY_MS: u64 = 5_000;
/// With this much video unsent, new pictures are not encoded at all: the
/// frame rate falls instead of the delay growing.
const SKIP_BACKLOG_MS: u32 = 300;
/// A feedback interval with fewer frames than this says nothing about delay.
const MIN_FEEDBACK_FRAMES: u16 = 3;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Encode 4:4:4 (sharper coloured text, more bits) instead of 4:2:0.
    pub chroma_444: bool,
    /// Hold this bitrate instead of adapting; the maximum-resolution setting
    /// still applies. For measurements.
    pub fixed_bitrate: Option<u32>,
    /// Log every feedback message.
    pub verbose: bool,
    /// How video frames travel. Other than on the ordered stream, the
    /// picture restarts from a recovery frame after an outage instead of
    /// playing what was missed; see the plan's "Video as datagrams" and
    /// "A stream per frame".
    pub video: VideoMode,
}

pub fn run(connection: Connection, options: Options) -> Result<(), String> {
    power::declare_user_activity();
    let mut awake = Awake::display();
    let mut native = display::size_when_there().ok_or("cannot read the main display's size")?;
    let started = Instant::now();
    let queue = Arc::new(Queue::default());
    let inbox = Arc::new(Inbox::default());
    let mut controller = match options.fixed_bitrate {
        Some(bitrate) => Controller::with_bitrate(native, 0, bitrate),
        None => Controller::new(native, 0),
    };
    let mut target = controller.target();

    let mut locked = lock::is_locked();
    let hello = |(width, height), locked| {
        Outgoing::Message(Message::Hello { version: PROTOCOL_VERSION, width, height, locked }.encode())
    };
    queue.push(hello(native, locked));

    let fps = Arc::new(AtomicU32::new(target.fps));
    let video = Video::new(queue.clone(), options.video, connection.frames.clone(), fps.clone(), started);
    let encoder = Arc::new(Encoder::new(target.bitrate_bps, target.fps, options.chroma_444, video.sink()));
    let skipped = Arc::new(AtomicU64::new(0));
    let capture = |config| {
        let (encoder, queue, skipped) = (encoder.clone(), queue.clone(), skipped.clone());
        let sink = move |image: &_| {
            if queue.backlog_ms() > SKIP_BACKLOG_MS {
                skipped.fetch_add(1, Relaxed);
            } else {
                encoder.encode(image, started.elapsed().as_micros() as u64);
            }
        };
        Capture::start(config, Box::new(sink))
    };
    let config = |t: &Target| CaptureConfig { width: t.width, height: t.height, fps: t.fps, bgra: options.chroma_444 };
    let mut picture = Picture::start(config(&target), capture)?;
    let threads = Threads::spawn(connection, queue.clone(), inbox.clone(), video.clone(), encoder.clone(), started)
        .map_err(|e| e.to_string())?;
    log::info(&format!(
        "session started: display {}x{}, {target:?}, locked={locked}, video as {}",
        native.0,
        native.1,
        options.video.describe()
    ));

    let mut reporter = Reporter::new(encoder.counters(), skipped.clone(), video.clone());
    let (counters, mut usage) = (encoder.counters(), Usage::default());
    let (mut last_adapt, mut last_state, mut last_log) = (0u64, 0u64, 0u64);
    let mut last_delay = None;
    while !inbox.closed.load(SeqCst) {
        std::thread::sleep(TICK);
        if let Ok(Ask::Pause { lock_screen, clipboard_sent }) = threads.asks.try_recv() {
            let first_frame = video.pause();
            picture.stop();
            encoder.pause();
            // The display may go to sleep now, the Mac may not.
            awake.change(Awake::system());
            let lock_failed = lock_screen && !lock::lock_screen();
            locked = lock::is_locked();
            let paused = Message::Paused { first_frame, clipboard_sent, locked, lock_failed };
            if !standby::hold(paused, &queue, &threads, &mut locked) {
                break;
            }
            power::declare_user_activity();
            awake.change(Awake::display());
            // What was measured before the pause says nothing about now.
            (usage, last_delay) = (Usage::default(), None);
            *inbox.feedback.lock().unwrap() = None;
            encoder.resume();
            video.resume();
            let now = started.elapsed().as_millis() as u64;
            controller.resume(now);
            (last_adapt, last_log) = (now, now);
        }
        let now = started.elapsed().as_millis() as u64;
        if inbox.keyframe_wanted.swap(false, SeqCst) {
            encoder.request_keyframe();
        }
        encoder.encode_again_if_requested(started.elapsed().as_micros() as u64);
        let mut wanted = None;
        if let Some((cap, view_height)) = inbox.max_resolution.lock().unwrap().take() {
            log::info(&format!("viewer set maximum resolution {} (window height {view_height} px)", cap.label()));
            wanted = Some(controller.set_ceiling(cap, view_height));
        }
        if now - last_adapt >= ADAPT_EVERY_MS {
            last_adapt = now;
            let feedback = inbox.feedback.lock().unwrap().take().filter(|f| f.frames >= MIN_FEEDBACK_FRAMES);
            last_delay = feedback.map(|f| f.delay_p50_ms as u32).or(last_delay);
            let signals = Signals {
                delay_p50_ms: feedback.map(|f| f.delay_p50_ms as u32),
                backlog_ms: queue.backlog_ms(),
                used_bps: usage.push(now, counters.bytes.load(Relaxed)),
            };
            if options.verbose {
                log::info(&format!(
                    "feedback {feedback:?} backlog {} ms, encoder output {:?} bps",
                    signals.backlog_ms, signals.used_bps
                ));
            }
            if options.fixed_bitrate.is_none() {
                wanted = Some(controller.update(now, signals));
            }
        }
        let restart = picture.broken(now);
        if restart {
            // Another display may be the main one now, of another size.
            if let Some(size) = display::size().filter(|size| *size != native) {
                log::info(&format!("display {}x{} -> {}x{}", native.0, native.1, size.0, size.1));
                native = size;
                wanted = Some(controller.set_native(native));
                queue.push(hello(native, locked));
            }
        }
        if let Some(new) = wanted.filter(|new| *new != target) {
            if new.bitrate_bps != target.bitrate_bps {
                encoder.set_bitrate(new.bitrate_bps);
            }
            if (new.width, new.height, new.fps) != (target.width, target.height, target.fps) {
                log::info(&format!(
                    "rung change: {}x{}@{} -> {}x{}@{} at {} bps",
                    target.width, target.height, target.fps, new.width, new.height, new.fps, new.bitrate_bps
                ));
                fps.store(new.fps, Relaxed);
                encoder.set_fps(new.fps);
                picture.reconfigure(config(&new));
            }
            target = new;
        }
        if restart {
            picture.restart(now, config(&target));
        }
        if lock::changed(&mut locked) || now - last_state >= STATE_EVERY_MS {
            last_state = now;
            queue.push(Outgoing::Message(Message::State { locked, bitrate_bps: target.bitrate_bps }.encode()));
        }
        if picture.came_back() {
            // Not before: the viewer gives the user keys and pointer back for it.
            queue.push(Outgoing::Message(Message::Resumed { locked }.encode()));
        }
        if now - last_log >= LOG_EVERY_MS {
            let path = threads.handle().report();
            log::info(&reporter.line(now, &target, queue.backlog_ms(), last_delay, path));
            last_log = now;
            last_delay = None;
        }
    }
    drop(picture);
    drop(encoder);
    queue.close();
    threads.finish();
    log::info("session ended");
    Ok(())
}
