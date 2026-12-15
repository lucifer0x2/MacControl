//! Two of the receiving threads of one connection: messages off the stream,
//! and video off the datagrams. Video on a stream per frame is in `frames`.
//! In a session with views their video is received by the threads in `views`.
//!
//! Receiving and decoding are separate threads so that a slow decoder start
//! cannot delay the arrival timestamps the host's rate control relies on.

use super::standby::Paused;
use super::views::Configs;
use super::{Desktop, Link, Session, Ui};
use macremote_proto::video::{self, Assembler, Event, Timing};
use macremote_proto::{read_message, Message, OLDEST_HOST_VERSION, PROTOCOL_VERSION, VIEWS_SINCE};
use macremote_transport::Datagrams;
use std::io::Read;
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
    pub(super) fn read_stream(&self, mut reader: impl Read, ui: &dyn Ui, epoch: Instant) {
        let mut configs = Configs::new();
        loop {
            match read_message(&mut reader) {
                Ok(Message::Hello { version, width, height, locked }) => {
                    let session = self.session();
                    if session == Session::None {
                        return; // the user has left in the meantime
                    }
                    let views = session == Session::Views;
                    let understood =
                        if views { VIEWS_SINCE..=VIEWS_SINCE } else { OLDEST_HOST_VERSION..=PROTOCOL_VERSION };
                    if !understood.contains(&version) {
                        ui.status(format!("Host speaks protocol {version}, this viewer {}", understood.end()));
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
                    if !views {
                        ui.hello(width, height);
                    } else {
                        if locked {
                            self.views_locked(true);
                        }
                        // Another display, while Desktop's view goes on.
                        if self.desktop() == Desktop::On {
                            ui.hello(width, height);
                        }
                    }
                    ui.connected(true);
                }
                // A host that sends its video on the stream.
                Ok(message @ (Message::VideoConfig { .. } | Message::VideoFrame { .. })) => {
                    self.on_streamed_video(None, message, &mut configs, epoch);
                }
                Ok(Message::State { locked, .. }) => self.on_lock_state(locked, ui),
                Ok(Message::Paused { first_frame, clipboard_sent, locked, lock_failed }) => {
                    self.on_paused(Paused { first_frame, clipboard_sent, locked, lock_failed }, ui);
                }
                Ok(Message::Resumed { locked }) => self.on_resumed(locked, ui),
                Ok(message) => self.on_view_message(message, &mut configs, ui, epoch),
                Err(_) => return,
            }
        }
    }

    /// Puts frames back together from datagrams until the connection ends, or
    /// the host turns out to send its video another way.
    pub(super) fn read_datagrams(&self, datagrams: Datagrams, epoch: Instant) {
        let mut assembler = Assembler::new(Timing::default());
        let mut first_frame = Some(0);
        let mut round_trip_read: Option<Instant> = None;
        let trace = std::env::var_os(TRACE_VARIABLE).is_some();
        let (mut last_frame_ms, mut last_trace_ms) = (0u64, 0u64);
        loop {
            if round_trip_read.is_none_or(|at| at.elapsed() >= ROUND_TRIP_EVERY) {
                round_trip_read = Some(Instant::now());
                if let Some(round_trip_ms) = self.round_trip_ms() {
                    assembler.set_round_trip(round_trip_ms);
                }
            }
            let busy = first_frame.is_some() && assembler.waiting();
            let received = match datagrams.receive(if busy { POLL_EVERY } else { ROUND_TRIP_EVERY }) {
                Ok(received) => received,
                Err(_) => return,
            };
            if self.video_elsewhere.load(Relaxed) {
                // Asked here, the host would take it to be about that video.
                return;
            }
            let wanted = self.first_frame();
            if std::mem::replace(&mut first_frame, wanted) != wanted {
                // The round-trip time is read again at once.
                (assembler, round_trip_read) = (Assembler::new(Timing::default()), None);
                assembler = assembler.starting_at(wanted.unwrap_or(0));
                last_frame_ms = epoch.elapsed().as_millis() as u64;
            }
            if wanted.is_none() {
                continue; // nothing is shown or asked for during a pause
            }
            if let Some(fragment) = received.as_deref().and_then(|datagram| video::parse(datagram).ok()) {
                assembler.on_fragment(epoch.elapsed().as_millis() as u64, &fragment);
            }
            let now_ms = epoch.elapsed().as_millis() as u64;
            for event in assembler.poll(now_ms) {
                match event {
                    Event::Frame(frame) => {
                        last_frame_ms = now_ms;
                        self.desktop.pass_on(None, frame, epoch);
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
                self.desktop.figures.lock().unwrap().tracker.on_losses(lost, repaired);
            }
        }
    }

    /// `None` without a connection.
    pub(super) fn round_trip_ms(&self) -> Option<u64> {
        self.handle.lock().unwrap().as_ref().map(|handle| handle.report().rtt.as_millis() as u64)
    }
}
