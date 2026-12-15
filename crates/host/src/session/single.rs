//! A session with one picture, the main display, as it has been since before
//! there were views. What goes over the wire is protocol 5 to the byte.

use super::ask::Ask;
use super::coming::Coming;
use super::context::Context;
use super::io::{Ends, Threads};
use super::picture::Step;
use super::pipeline::Pipeline;
use super::reader::Pictures;
use super::remote::Remote;
use super::report::PathReporter;
use super::typing::Typing;
use super::{standby, ADAPT_EVERY_MS, LOG_EVERY_MS, STATE_EVERY_MS, TICK};
use crate::adapt::{Budget, Signals};
use crate::log;
use crate::stage::StaysAwake;
use macremote_proto::{Message, DESKTOP, PROTOCOL_VERSION};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

struct Single {
    context: Arc<Context>,
    /// Of the display, in pixels.
    native: (u32, u32),
    budget: Budget,
    pipeline: Pipeline,
    locked: bool,
}

pub fn run(context: Arc<Context>, ends: Ends, asks: Sender<Ask>, asked: Receiver<Ask>) -> Result<(), String> {
    let stage = context.stage.clone();
    stage.declare_activity();
    let mut awake = stage.keep_awake(StaysAwake::Display);
    let native = context.display_size().ok_or("cannot read the main display's size")?;
    let mut budget = Budget::new(0, context.options.fixed_bitrate);
    budget.add(0, DESKTOP, native);
    let remote = Arc::new(Remote::default());
    let pipeline = Pipeline::new(&context, None, None, remote.clone(), || ());
    let locked = stage.is_locked();
    let mut session = Single { context: context.clone(), native, budget, pipeline, locked };
    session.hello();
    session.capture(0)?;
    let coming = Arc::new(Coming::default());
    let hands = Typing::start(coming.clone(), move || stage.desktop_hands()).map_err(|e| e.to_string())?;
    let threads =
        Threads::spawn(ends, &context, coming, hands, |_| Pictures::One(remote), asks).map_err(|e| e.to_string())?;
    if let Some(target) = session.pipeline.target {
        let ((width, height), video) = (session.native, context.options.video.describe());
        log::info(&format!("session started: display {width}x{height}, {target:?}, locked={locked}, video as {video}"));
    }

    let stage = &context.stage;
    let mut path = PathReporter::default();
    let (mut last_adapt, mut last_state, mut last_log) = (0u64, 0u64, 0u64);
    while !threads.closed() {
        if let Ok(Ask::Pause { lock_screen, clipboard_sent }) = asked.recv_timeout(TICK) {
            let pipeline = &mut session.pipeline;
            let first_frame = pipeline.video.pause();
            pipeline.picture.stop();
            pipeline.encoder.pause();
            // The display may go to sleep now, the Mac may not.
            awake = stage.keep_awake(StaysAwake::System);
            let lock_failed = lock_screen && !stage.lock_screen();
            session.locked = stage.is_locked();
            let paused = Message::Paused { first_frame, clipboard_sent, locked: session.locked, lock_failed };
            if !standby::hold(paused, &context, &threads, &asked, &mut session.locked) {
                break;
            }
            stage.declare_activity();
            awake = stage.keep_awake(StaysAwake::Display);
            let pipeline = &mut session.pipeline;
            pipeline.forget_measurements();
            pipeline.encoder.resume();
            pipeline.video.resume();
            let now = context.now_ms();
            session.budget.resume(now);
            (last_adapt, last_log) = (now, now);
        }
        let now = context.now_ms();
        session.pipeline.serve_requests();
        session.take_resolution();
        if now - last_adapt >= ADAPT_EVERY_MS {
            last_adapt = now;
            let seen = session.pipeline.look_back(now);
            let (delay_p50_ms, backlog_ms, used_bps) = (seen.delay_p50_ms, seen.backlog_ms, seen.used_bps);
            session.budget.update(now, Signals { delay_p50_ms, backlog_ms, used_bps });
        }
        if session.pipeline.picture.broken(now) {
            let before = session.pipeline.picture.display();
            match session.capture(now) {
                Ok(()) => {
                    log::info(&format!("capture restarted, display {before} -> {}", session.pipeline.picture.display()))
                }
                Err(error) => log::warn(&format!("capture restart failed: {error}")),
            }
        }
        session.apply();
        if context.lock_changed(&mut session.locked) || now - last_state >= STATE_EVERY_MS {
            last_state = now;
            context.send(Message::State { locked: session.locked, bitrate_bps: session.budget.bitrate_bps() });
        }
        if session.pipeline.picture.came_back() {
            // Not before: the viewer gives the user keys and pointer back for it.
            context.send(Message::Resumed { locked: session.locked });
        }
        if now - last_log >= LOG_EVERY_MS {
            last_log = now;
            if let Some(line) = session.pipeline.report(now) {
                log::info(&format!("{line} | {}", path.line(threads.handle().report())));
            }
        }
    }
    session.pipeline.close();
    threads.finish();
    drop(awake);
    log::info("session ended");
    Ok(())
}

impl Single {
    fn hello(&self) {
        let (width, height) = self.native;
        self.context.send(Message::Hello { version: PROTOCOL_VERSION, width, height, locked: self.locked });
    }

    /// Captures what is the main display now, and waits until that runs.
    fn capture(&mut self, now_ms: u64) -> Result<(), String> {
        self.pipeline.picture.find(now_ms);
        match self.pipeline.picture.wait() {
            // Another display may be the main one now, of another size.
            Step::Found(surface) if surface.pixels != self.native => {
                let (before, now) = (self.native, surface.pixels);
                log::info(&format!("display {}x{} -> {}x{}", before.0, before.1, now.0, now.1));
                self.native = now;
                self.budget.set_native(DESKTOP, now);
                self.hello();
            }
            Step::Failed(problem) => return Err(problem.to_string()),
            _ => {}
        }
        let target = self.budget.target(DESKTOP).ok_or("there is no picture to capture")?;
        self.pipeline.begin(target);
        match self.pipeline.picture.wait() {
            Step::Failed(problem) => Err(problem.to_string()),
            _ => Ok(()),
        }
    }

    fn take_resolution(&mut self) {
        if let Some((cap, view_height)) = self.pipeline.remote.max_resolution.lock().unwrap().take() {
            log::info(&format!("viewer set maximum resolution {} (window height {view_height} px)", cap.label()));
            self.budget.set_ceiling(DESKTOP, cap, view_height);
        }
    }

    fn apply(&mut self) {
        if let Some(target) = self.budget.target(DESKTOP) {
            self.pipeline.apply(target);
        }
    }
}
