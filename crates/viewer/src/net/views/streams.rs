//! Video on a stream per frame in a session with views: the counterpart of
//! `frames`, with a sequencer for each view, all in `ViewFrames`.

use super::{Link, Running};
use crate::net::frames::{timing_now, MAX_EVENTS_PER_ROUND};
use crate::net::receive::{POLL_EVERY, ROUND_TRIP_EVERY, TRACE_VARIABLE};
use macremote_proto::video::{Timing, ViewFrames, ViewStep};
use macremote_proto::Message;
use macremote_transport::{FrameEvent, FrameReceiver};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

impl Link {
    /// Hands frames to the decoders of their views until the connection ends.
    pub(in crate::net) fn read_view_frames(&self, receiver: FrameReceiver, epoch: Instant) {
        let mut frames = ViewFrames::new(Timing::default());
        let mut running = Running::default();
        let trace = std::env::var_os(TRACE_VARIABLE).is_some();
        let mut round_trip_read: Option<Instant> = None;
        let now = || epoch.elapsed().as_millis() as u64;
        loop {
            if round_trip_read.is_none_or(|at| at.elapsed() >= ROUND_TRIP_EVERY) {
                round_trip_read = Some(Instant::now());
                if let Some(round_trip_ms) = self.round_trip_ms() {
                    frames.set_timing(timing_now(round_trip_ms));
                }
            }
            let mut wait = if frames.waiting() { POLL_EVERY } else { ROUND_TRIP_EVERY };
            for _ in 0..MAX_EVENTS_PER_ROUND {
                let Ok(event) = receiver.next(wait) else { return };
                // Before the event is used: it may be the first of a new view.
                self.follow(&mut running, &mut frames);
                let Some(event) = event else { break };
                wait = Duration::ZERO;
                match event {
                    FrameEvent::Opened { stream } => {
                        self.video_elsewhere.store(true, Relaxed);
                        frames.on_stream(stream);
                    }
                    FrameEvent::Data { stream, bytes } => frames.on_data(now(), stream, &bytes),
                    FrameEvent::End { stream } => frames.on_end(stream),
                    FrameEvent::Reset { stream } => frames.on_reset(stream),
                }
            }
            let now_ms = now();
            for step in frames.poll(now_ms) {
                match step {
                    ViewStep::Frame(key, frame) => {
                        if let Some(receiving) = running.views.get(&key) {
                            receiving.view.pass_on(Some(key), frame, epoch);
                        }
                    }
                    ViewStep::Stop { stream } => receiver.stop(stream),
                    ViewStep::Recover { key, from } => {
                        if trace {
                            let state = frames.describe(key, now_ms);
                            eprintln!("{now_ms} ms: asking to recover from {from}; {state}");
                        }
                        if let Some(receiving) = running.views.get(&key) {
                            receiving.line.send(&Message::Recover { from });
                        }
                    }
                }
            }
            for (key, receiving) in &running.views {
                let lost = frames.take_lost(*key);
                if lost > 0 {
                    receiving.view.figures.lock().unwrap().tracker.on_losses(lost, 0);
                }
            }
        }
    }

    /// Starts and stops in `frames` what did since the last time.
    fn follow(&self, running: &mut Running, frames: &mut ViewFrames) {
        let before = running.views.keys().copied().collect::<Vec<_>>();
        if self.look_at_views(running) {
            before.into_iter().filter(|key| !running.views.contains_key(key)).for_each(|key| frames.stop(key));
            running.views.keys().for_each(|key| frames.start(*key));
        }
    }
}
