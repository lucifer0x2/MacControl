//! Two of the receiving threads of one connection: messages off the stream,
//! and video off the datagrams. Video on a stream per frame is in `frames`.
//!
//! Receiving and decoding are separate threads so that a slow decoder start
//! cannot delay the arrival timestamps the host's rate control relies on.

use super::decode::{Config, Picture};
use super::{Link, Ui};
use macremote_proto::video::{self, Assembler, Event, Frame, FrameKind, Timing};
use macremote_proto::{read_message, Message, OLDEST_HOST_VERSION, PROTOCOL_VERSION};
use macremote_transport::{Datagrams, Reader};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// How often the assembler, or the sequencer in `frames`, looks at its clocks
/// while it waits for something that may not come.
pub(super) const POLL_EVERY: Duration = Duration::from_millis(5);
/// How often it is told the path's round-trip time, and how long its thread
/// sleeps while it waits for nothing.
pub(super) const ROUND_TRIP_EVERY: Duration = Duration::from_millis(250);
/// Set to have the video thread say on standard error what it asks the host
/// for and where it stands when the picture stops.
pub(super) const TRACE_VARIABLE: &str = "MACREMOTE_TRACE_VIDEO";
pub(super) const TRACE_STALL_AFTER_MS: u64 = 250;

impl Link {
    pub(super) fn read_stream(&self, mut reader: Reader, ui: &dyn Ui, epoch: Instant) {
        // Comes right before the key frame it belongs to.
        let mut config = None;
        loop {
            match read_message(&mut reader) {
                Ok(Message::Hello { version, width, height, locked }) => {
                    if !(OLDEST_HOST_VERSION..=PROTOCOL_VERSION).contains(&version) {
                        ui.status(format!("Host speaks protocol {version}, this viewer {PROTOCOL_VERSION}"));
                        return;
                    }
                    let mut live = self.live.lock().unwrap();
                    let first = !live.connected;
                    live.connected = true;
                    live.version = version;
                    live.locked = locked;
                    drop(live);
                    if first {
                        self.clipboard_connected();
                    }
                    ui.hello(width, height);
                    ui.connected(true);
                }
                // A host that sends its video on the stream.
                Ok(Message::VideoConfig { width, height, parameter_sets, .. }) => {
                    config = Some(Config { width, height, parameter_sets });
                }
                Ok(Message::VideoFrame { capture_us, keyframe, data, .. }) => {
                    self.video_elsewhere.store(true, Relaxed);
                    let arrival_us = epoch.elapsed().as_micros() as u64;
                    self.live.lock().unwrap().tracker.on_frame(capture_us, arrival_us, data.len());
                    let config = config.take();
                    self.decoding.push(Picture {
                        config,
                        capture_us,
                        keyframe,
                        restarts: keyframe,
                        data,
                        confirm: None,
                    });
                }
                Ok(Message::State { locked, .. }) => self.live.lock().unwrap().locked = locked,
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }

    /// Puts frames back together from datagrams until the connection ends, or
    /// the host turns out to send its video another way.
    pub(super) fn read_datagrams(&self, datagrams: Datagrams, epoch: Instant) {
        let mut assembler = Assembler::new(Timing::default());
        let mut round_trip_read: Option<Instant> = None;
        let trace = std::env::var_os(TRACE_VARIABLE).is_some();
        let (mut last_frame_ms, mut last_trace_ms) = (0u64, 0u64);
        loop {
            if round_trip_read.is_none_or(|at| at.elapsed() >= ROUND_TRIP_EVERY) {
                round_trip_read = Some(Instant::now());
                if let Some(handle) = self.handle.lock().unwrap().as_ref() {
                    assembler.set_round_trip(handle.report().rtt.as_millis() as u64);
                }
            }
            match datagrams.receive(if assembler.waiting() { POLL_EVERY } else { ROUND_TRIP_EVERY }) {
                Ok(Some(datagram)) => {
                    if let Ok(fragment) = video::parse(&datagram) {
                        assembler.on_fragment(epoch.elapsed().as_millis() as u64, &fragment);
                    }
                }
                Ok(None) => {}
                Err(_) => return,
            }
            if self.video_elsewhere.load(Relaxed) {
                // Asked here, the host would take it to be about that video.
                return;
            }
            let now_ms = epoch.elapsed().as_millis() as u64;
            for event in assembler.poll(now_ms) {
                match event {
                    Event::Frame(frame) => {
                        last_frame_ms = now_ms;
                        self.pass_on(frame, epoch);
                    }
                    Event::Resend { frame, fragments } => self.send(&Message::Resend { frame, fragments }),
                    Event::Recover { from } => {
                        if trace {
                            eprintln!("{now_ms} ms: asking to recover from {from}; {}", assembler.describe(now_ms));
                        }
                        self.send(&Message::Recover { from });
                    }
                }
            }
            if trace && now_ms.saturating_sub(last_frame_ms.max(last_trace_ms)) >= TRACE_STALL_AFTER_MS {
                last_trace_ms = now_ms;
                eprintln!("{now_ms} ms: no frame for {} ms; {}", now_ms - last_frame_ms, assembler.describe(now_ms));
            }
            let (lost, repaired) = assembler.take_counts();
            if lost + repaired > 0 {
                self.live.lock().unwrap().tracker.on_losses(lost, repaired);
            }
        }
    }

    pub(super) fn pass_on(&self, frame: Frame, epoch: Instant) {
        let Frame { info, body, .. } = frame;
        let arrival_us = epoch.elapsed().as_micros() as u64;
        self.live.lock().unwrap().tracker.on_frame(info.capture_us, arrival_us, body.len());
        let keyframe = info.kind == FrameKind::Key;
        let (config, data) = if keyframe {
            // A key frame that does not read as one is dropped; the decoder
            // then asks for another when the next frame fails.
            let Ok((Message::VideoConfig { width, height, parameter_sets, .. }, access_unit)) =
                video::split_key_body(&body)
            else {
                return;
            };
            (Some(Config { width, height, parameter_sets }), access_unit.to_vec())
        } else {
            (None, body)
        };
        self.decoding.push(Picture {
            config,
            capture_us: info.capture_us,
            keyframe,
            restarts: info.kind != FrameKind::Delta,
            data,
            confirm: info.confirm.then_some(info.number),
        });
    }
}
