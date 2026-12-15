//! Video that arrives on a stream per frame: the third receiving thread of
//! a connection. The transport repairs what is lost; this thread puts the
//! frames in order for the decoder and asks the host to skip ahead when the
//! picture falls behind (see `Sequencer`).

use super::receive::{POLL_EVERY, ROUND_TRIP_EVERY, TRACE_STALL_AFTER_MS, TRACE_VARIABLE};
use super::Link;
use macremote_proto::video::{Sequencer, Step, Timing};
use macremote_proto::Message;
use macremote_transport::{FrameEvent, FrameReceiver};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// Events taken in before the sequencer is asked what to do: after an outage
/// many arrive at once, and it decides better knowing all of them.
pub(super) const MAX_EVENTS_PER_ROUND: usize = 256;
/// For measurements: overrides how far behind the picture may fall before
/// the host is asked to skip ahead, in milliseconds.
const BEHIND_VARIABLE: &str = "MACREMOTE_BEHIND_MS";
/// A gap between frames this long is traced when the frame after it comes.
const PAUSE_MS: u64 = 100;

/// The waits to go by on a path with this round-trip time.
pub(super) fn timing_now(round_trip_ms: u64) -> Timing {
    let behind_ms = std::env::var(BEHIND_VARIABLE).ok().and_then(|value| value.parse::<u64>().ok());
    let timing = Timing::for_round_trip(round_trip_ms);
    Timing { behind_ms: behind_ms.unwrap_or(timing.behind_ms), ..timing }
}

impl Link {
    /// Hands frames to the decoder until the connection ends.
    pub(super) fn read_frames(&self, receiver: FrameReceiver, epoch: Instant) {
        let mut sequencer = Sequencer::new(Timing::default());
        let mut first_frame = Some(0);
        let trace = std::env::var_os(TRACE_VARIABLE).is_some();
        let mut round_trip_read: Option<Instant> = None;
        let (mut last_frame_ms, mut last_trace_ms) = (0u64, 0u64);
        let now = || epoch.elapsed().as_millis() as u64;
        loop {
            if round_trip_read.is_none_or(|at| at.elapsed() >= ROUND_TRIP_EVERY) {
                round_trip_read = Some(Instant::now());
                if let Some(round_trip_ms) = self.round_trip_ms() {
                    sequencer.set_timing(timing_now(round_trip_ms));
                }
            }
            let busy = first_frame.is_some() && sequencer.waiting();
            let mut wait = if busy { POLL_EVERY } else { ROUND_TRIP_EVERY };
            for _ in 0..MAX_EVENTS_PER_ROUND {
                let Ok(event) = receiver.next(wait) else { return };
                // Before the event is used: it may be the first after a pause.
                let wanted = self.first_frame();
                if std::mem::replace(&mut first_frame, wanted) != wanted {
                    // The round-trip time is read again at once.
                    (sequencer, round_trip_read) = (Sequencer::new(Timing::default()), None);
                    sequencer = sequencer.starting_at(wanted.unwrap_or(0));
                    last_frame_ms = 0;
                }
                let Some(event) = event else { break };
                wait = Duration::ZERO;
                if wanted.is_none() {
                    continue;
                }
                match event {
                    FrameEvent::Opened { stream } => {
                        self.video_elsewhere.store(true, Relaxed);
                        sequencer.on_stream(now(), stream);
                    }
                    FrameEvent::Data { stream, bytes } => sequencer.on_data(now(), stream, &bytes),
                    FrameEvent::End { stream } => sequencer.on_end(stream),
                    FrameEvent::Reset { stream } => sequencer.on_reset(stream),
                }
            }
            if first_frame.is_none() {
                continue; // nothing is shown or asked for during a pause
            }
            let now_ms = now();
            for step in sequencer.poll(now_ms) {
                match step {
                    Step::Frame(frame) => {
                        if trace && last_frame_ms > 0 && now_ms - last_frame_ms >= PAUSE_MS {
                            let (number, kind) = (frame.info.number, frame.info.kind);
                            eprintln!("{now_ms} ms: frame {number} {kind:?} after {} ms", now_ms - last_frame_ms);
                        }
                        last_frame_ms = now_ms;
                        self.desktop.pass_on(None, frame, epoch);
                    }
                    Step::Stop { stream } => receiver.stop(stream),
                    Step::Recover { from } => {
                        if trace {
                            eprintln!("{now_ms} ms: asking to recover from {from}; {}", sequencer.describe(now_ms));
                        }
                        self.send(&Message::Recover { from });
                    }
                }
            }
            if trace
                && last_frame_ms > 0
                && now_ms.saturating_sub(last_frame_ms.max(last_trace_ms)) >= TRACE_STALL_AFTER_MS
            {
                last_trace_ms = now_ms;
                eprintln!("{now_ms} ms: no frame for {} ms; {}", now_ms - last_frame_ms, sequencer.describe(now_ms));
            }
            let lost = sequencer.take_lost();
            if lost > 0 {
                self.desktop.figures.lock().unwrap().tracker.on_losses(lost, 0);
            }
        }
    }
}
