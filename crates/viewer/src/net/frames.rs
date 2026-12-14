//! Video that arrives on a stream per frame: the third receiving thread of
//! a connection. The transport repairs what is lost; this thread puts the
//! frames in order for the decoder and asks the host to skip ahead when the
//! picture falls behind (see `Sequencer`).

use super::decode::Decode;
use super::receive::{TRACE_STALL_AFTER_MS, TRACE_VARIABLE};
use super::Link;
use macremote_proto::video::{Sequencer, Step, Timing};
use macremote_proto::Message;
use macremote_transport::{FrameEvent, FrameReceiver};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// How often the sequencer looks at its clocks when nothing arrives.
const POLL_EVERY: Duration = Duration::from_millis(5);
/// How often the sequencer is told the path's round-trip time.
const ROUND_TRIP_EVERY: Duration = Duration::from_millis(250);
/// Events taken in before the sequencer is asked what to do: after an outage
/// many arrive at once, and it decides better knowing all of them.
const MAX_EVENTS_PER_ROUND: usize = 256;
/// For measurements: overrides how far behind the picture may fall before
/// the host is asked to skip ahead, in milliseconds.
const BEHIND_VARIABLE: &str = "MACREMOTE_BEHIND_MS";
/// A gap between frames this long is traced when the frame after it comes.
const PAUSE_MS: u64 = 100;

impl Link {
    /// Hands frames to the decoder until the connection ends.
    pub(super) fn read_frames(&self, receiver: FrameReceiver, to_decoder: &Sender<Decode>, epoch: Instant) {
        let mut sequencer = Sequencer::new(Timing::default());
        let behind_ms = std::env::var(BEHIND_VARIABLE).ok().and_then(|value| value.parse::<u64>().ok());
        let trace = std::env::var_os(TRACE_VARIABLE).is_some();
        let mut round_trip_read: Option<Instant> = None;
        let (mut last_frame_ms, mut last_trace_ms) = (0u64, 0u64);
        let now = || epoch.elapsed().as_millis() as u64;
        loop {
            if round_trip_read.is_none_or(|at| at.elapsed() >= ROUND_TRIP_EVERY) {
                round_trip_read = Some(Instant::now());
                if let Some(handle) = self.handle.lock().unwrap().as_ref() {
                    let timing = Timing::for_round_trip(handle.report().rtt.as_millis() as u64);
                    sequencer.set_timing(Timing { behind_ms: behind_ms.unwrap_or(timing.behind_ms), ..timing });
                }
            }
            let mut wait = POLL_EVERY;
            for _ in 0..MAX_EVENTS_PER_ROUND {
                match receiver.next(wait) {
                    Ok(Some(FrameEvent::Opened { stream })) => {
                        self.video_elsewhere.store(true, Relaxed);
                        sequencer.on_stream(now(), stream);
                    }
                    Ok(Some(FrameEvent::Data { stream, bytes })) => sequencer.on_data(now(), stream, &bytes),
                    Ok(Some(FrameEvent::End { stream })) => sequencer.on_end(stream),
                    Ok(Some(FrameEvent::Reset { stream })) => sequencer.on_reset(stream),
                    Ok(None) => break,
                    Err(_) => return,
                }
                wait = Duration::ZERO;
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
                        if self.pass_on(frame, to_decoder, epoch).is_none() {
                            return;
                        }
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
                self.live.lock().unwrap().tracker.on_losses(lost, 0);
            }
        }
    }
}
