//! The connection threads of a session and the state they share with it. Input
//! has a thread of its own, as a paste may have to wait for its text.

use super::clipboard::SharedClipboard;
use super::coming::{may_paste, Coming, WAIT_AT_MOST};
use super::outgoing::{write_loop, Lanes, Queue, Shared};
use super::video::Video;
use crate::encoder::Encoder;
use crate::input::Injector;
use crate::log;
use macremote_proto::{read_message, Feedback, InputEvent, MaxRes, Message};
use macremote_transport::{Connection, Handle, Reader};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

/// What the reader thread leaves for the session loop to pick up.
#[derive(Default)]
pub struct Inbox {
    pub feedback: Mutex<Option<Feedback>>,
    /// `(setting, viewer video height in pixels)`.
    pub max_resolution: Mutex<Option<(MaxRes, u32)>>,
    pub keyframe_wanted: AtomicBool,
    pub closed: AtomicBool,
}

pub struct Threads {
    handle: Handle,
    threads: Vec<JoinHandle<()>>,
}

impl Threads {
    pub fn spawn(
        connection: Connection,
        queue: Arc<Queue>,
        inbox: Arc<Inbox>,
        video: Arc<Video>,
        encoder: Arc<Encoder>,
        epoch: Instant,
    ) -> std::io::Result<Threads> {
        let Connection { reader, writer, datagrams, frames, bulk_reader, bulk_writer, handle } = connection;
        let lanes = Lanes { writer, datagrams, frames, mode: video.mode };
        let sending = video.clone();
        let clipboard = Arc::new(SharedClipboard::start(bulk_writer));
        let (events, typed) = mpsc::channel();
        let coming = clipboard.coming.clone();
        let input = std::thread::Builder::new().name("input".into()).spawn(move || inject_loop(typed, &coming))?;
        let texts = {
            let clipboard = clipboard.clone();
            std::thread::Builder::new().name("texts".into()).spawn(move || clipboard.take_from(bulk_reader))?
        };
        let reader = {
            let (queue, inbox) = (queue.clone(), inbox.clone());
            std::thread::Builder::new().name("reader".into()).spawn(move || {
                read_loop(reader, &inbox, &video, &encoder, &clipboard, events);
                clipboard.coming.end();
                inbox.closed.store(true, SeqCst);
                queue.close();
            })?
        };
        let writer = std::thread::Builder::new().name("writer".into()).spawn(move || {
            let cut_short = &sending.counters.unsent;
            write_loop(lanes, Shared { queue: &queue, sent: &sending.sent, cut_short, epoch });
            inbox.closed.store(true, SeqCst);
            queue.close();
        })?;
        Ok(Threads { handle, threads: vec![reader, writer, input, texts] })
    }

    /// For the path statistics in the session's log line.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    /// Closes the connection and waits for its threads.
    pub fn finish(self) {
        self.handle.close();
        for thread in self.threads {
            let _ = thread.join();
        }
    }
}

/// Injects what the viewer's user types and points at, in order, until the
/// reader thread is gone.
fn inject_loop(events: Receiver<InputEvent>, coming: &Coming) {
    let mut injector = Injector::new();
    for event in events {
        if may_paste(&event) && !coming.wait(WAIT_AT_MOST) {
            break; // it would paste something else
        }
        injector.handle(event);
    }
    injector.release_all();
}

/// The viewer's reports about lost video are acted on here, not in the
/// session's loop: every millisecond until a lost frame is repaired is a
/// millisecond the picture stands still.
fn read_loop(
    mut reader: Reader,
    inbox: &Inbox,
    video: &Video,
    encoder: &Encoder,
    clipboard: &SharedClipboard,
    events: Sender<InputEvent>,
) {
    loop {
        match read_message(&mut reader) {
            Ok(Message::Input(event)) => drop(events.send(event)),
            Ok(Message::Feedback(feedback)) => {
                video.counters.lost.fetch_add(feedback.lost as u64, Relaxed);
                video.counters.repaired.fetch_add(feedback.repaired as u64, Relaxed);
                *inbox.feedback.lock().unwrap() = Some(feedback);
            }
            Ok(Message::MaxResolution { cap, view_height, .. }) => {
                *inbox.max_resolution.lock().unwrap() = Some((cap, view_height as u32));
            }
            Ok(Message::RequestKeyframe) => inbox.keyframe_wanted.store(true, SeqCst),
            Ok(Message::Resend { frame, fragments }) => video.resend(frame, &fragments),
            Ok(Message::Confirm { frame }) => {
                if let Some(token) = video.confirmed(frame) {
                    encoder.acknowledge(token);
                }
            }
            Ok(Message::Recover { from }) => {
                if video.needs_recovery(from) {
                    encoder.request_recovery();
                }
            }
            Ok(Message::ClipboardComing) => clipboard.coming.announced(),
            Ok(Message::RequestClipboard) => clipboard.give(),
            Ok(Message::WatchClipboard { on }) => clipboard.watch(on),
            // Not into the log with the rest: it may hold anything.
            Ok(Message::Clipboard { .. }) => log::warn("clipboard: ignoring a text that came among the input"),
            Ok(other) => log::warn(&format!("ignoring a host-to-viewer message from the viewer: {other:?}")),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::UnexpectedEof {
                    log::warn(&format!("connection read failed: {error}"));
                }
                return;
            }
        }
    }
}
