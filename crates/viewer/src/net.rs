//! The connection to the host. The reader thread waits for the user to name
//! a host (see `target`), opens the direct path to it, takes messages off the
//! stream and opens the path again when it drops;
//! while connected two more threads take the video off the datagrams (see
//! `receive`) and off the per-frame streams (see `frames`), whichever the
//! host uses, one takes in the host's clipboard, and another writes what the
//! others want sent, so that none of them ever waits for the network (the
//! clipboard's text apart, see `outbox`). The decoder thread feeds the video sink
//! (see `decode`); the ticker sends feedback and refreshes the status text
//! (see `live`).

mod clipboard;
mod decode;
mod frames;
mod live;
mod outbox;
mod receive;
mod route;
mod signin;
mod target;

pub use route::{check_peer, Route, DEFAULT_REMOTE_COMMAND};

use crate::display::FrameSink;
use decode::DecodeQueue;
use live::{Live, FEEDBACK_EVERY};
use macremote_proto::{MaxRes, Message};
use macremote_transport::{Connection, Handle, Writer};
use outbox::Outbox;
use signin::SignIn;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use target::{Target, Wanted};

/// Every attempt has the host open hundreds of sockets, so not too often.
const RECONNECT_AFTER: Duration = Duration::from_secs(3);

/// What the network threads tell the user interface. Called off the main thread.
pub trait Ui: Send + Sync {
    /// The host's display size is known.
    fn hello(&self, width: u32, height: u32);
    fn status(&self, text: String);
    fn connected(&self, connected: bool);
    /// The host could not be reached, and no further attempt follows.
    fn failed(&self, error: String);
    /// The host lets this viewer in once the user has signed in at `url`.
    fn sign_in(&self, url: &str);
}

pub struct Link {
    target: Arc<Target>,
    /// `None` while not connected.
    outbox: Mutex<Option<Arc<Outbox>>>,
    handle: Mutex<Option<Handle>>,
    /// Sent again after every reconnect.
    max_resolution: Mutex<(MaxRes, u16, u16)>,
    live: Mutex<Live>,
    /// The connection's video came on the stream or on streams of its own,
    /// so the datagram thread has nothing to ask the host for.
    video_elsewhere: AtomicBool,
    decoding: DecodeQueue,
    clipboard: clipboard::Shared,
}

impl Link {
    pub fn new() -> Arc<Link> {
        Arc::new(Link {
            target: Arc::default(),
            outbox: Mutex::new(None),
            handle: Mutex::new(None),
            max_resolution: Mutex::new((MaxRes::Auto, 0, 0)),
            live: Mutex::default(),
            video_elsewhere: AtomicBool::new(false),
            decoding: DecodeQueue::default(),
            clipboard: Default::default(),
        })
    }

    /// Queues one message if connected and returns at once.
    pub fn send(&self, message: &Message) {
        if let Some(outbox) = self.outbox.lock().unwrap().as_ref() {
            outbox.send(message);
        }
    }

    /// What the current connection's video looked like, for measurement runs.
    pub fn summary(&self) -> String {
        self.live.lock().unwrap().tracker.summary().to_string()
    }

    /// Connects to `route`, leaving the host it was connected to. With
    /// `retry` a failed first attempt is tried again like a lost connection;
    /// without, it is reported with `Ui::failed` and given up. Returns at once.
    pub fn connect(&self, route: Route, retry: bool) {
        self.target.set(Some(route), retry);
        self.hang_up();
    }

    /// Leaves the host and stays unconnected. Returns at once.
    pub fn disconnect(&self) {
        self.target.set(None, false);
        self.hang_up();
    }

    /// Nothing goes to the host or comes from it any more. Returns at once;
    /// the reader thread then ends what is left of the connection.
    fn hang_up(&self) {
        *self.outbox.lock().unwrap() = None;
        if let Some(handle) = self.handle.lock().unwrap().as_ref() {
            handle.hang_up();
        }
    }

    /// Tells the host this viewer is leaving, so it need not wait for a
    /// timeout to end the session. Waits a moment for that to be sent: call
    /// before the process exits.
    pub fn close(&self) {
        // Two statements, so that the lock is not held during the wait.
        let handle = self.handle.lock().unwrap().take();
        if let Some(handle) = handle {
            handle.close();
        }
    }

    pub fn set_max_resolution(&self, cap: MaxRes, view_width: u16, view_height: u16) {
        let mut current = self.max_resolution.lock().unwrap();
        if *current != (cap, view_width, view_height) {
            *current = (cap, view_width, view_height);
            self.send(&Message::MaxResolution { cap, view_width, view_height });
        }
    }

    /// Without a `sink` the video is received and measured but not shown.
    pub fn start(self: &Arc<Self>, sink: Option<Box<dyn FrameSink>>, ui: Arc<dyn Ui>) {
        self.start_clipboard();
        let link = self.clone();
        std::thread::Builder::new()
            .name("decoder".into())
            .spawn(move || link.decode_forever(sink))
            .expect("spawn decoder thread");
        let (link, reader_ui) = (self.clone(), ui.clone());
        std::thread::Builder::new()
            .name("reader".into())
            .spawn(move || link.read_forever(reader_ui))
            .expect("spawn reader thread");
        let link = self.clone();
        std::thread::Builder::new()
            .name("ticker".into())
            .spawn(move || loop {
                std::thread::sleep(FEEDBACK_EVERY);
                link.tick(&*ui);
            })
            .expect("spawn ticker thread");
    }

    fn read_forever(&self, ui: Arc<dyn Ui>) {
        let epoch = Instant::now();
        loop {
            let Wanted { route, generation, retry } = self.target.wait();
            let mut reached = false;
            while self.target.holds(generation) {
                ui.status(format!("Opening a direct path to {}…", route.peer));
                let sign_in = SignIn::new(ui.clone(), self.target.clone(), generation);
                match route.connect(&|line| eprintln!("{line}"), sign_in.clone()) {
                    // Disconnect or another host while this one was being reached.
                    Ok(connection) if !self.target.holds(generation) => connection.handle.close(),
                    Ok(connection) => {
                        reached = true;
                        self.serve(connection, generation, &*ui, epoch);
                        ui.connected(false);
                        let lost = self.target.holds(generation);
                        ui.status(if lost { "Connection lost" } else { "Not connected" }.to_string());
                    }
                    Err(_) if !self.target.holds(generation) => {}
                    Err(error) if sign_in.left_open() || (!reached && !retry) => {
                        eprintln!("no connection: {error}");
                        self.target.give_up(generation);
                        ui.failed(error.to_string());
                    }
                    Err(error) => {
                        eprintln!("no connection: {error}");
                        ui.status(format!("No connection: {error}"));
                    }
                }
                self.target.pause(generation, RECONNECT_AFTER);
            }
        }
    }

    /// Runs the threads of one connection until it ends.
    fn serve(&self, connection: Connection, generation: u64, ui: &dyn Ui, epoch: Instant) {
        let Connection { reader, writer, datagrams, frames, bulk_reader, bulk_writer, handle } = connection;
        let (messages, outgoing) = mpsc::channel();
        let outbox = Outbox::new(messages, bulk_writer);
        self.decoding.open(&outbox);
        *self.outbox.lock().unwrap() = Some(outbox);
        *self.handle.lock().unwrap() = Some(handle);
        if !self.target.holds(generation) {
            // Disconnect or another host, just before there was a handle to
            // hang up with.
            self.hang_up();
        }
        self.video_elsewhere.store(false, Relaxed);
        let (cap, view_width, view_height) = *self.max_resolution.lock().unwrap();
        self.send(&Message::MaxResolution { cap, view_width, view_height });
        std::thread::scope(|scope| {
            scope.spawn(|| self.read_datagrams(datagrams, epoch));
            scope.spawn(|| self.read_frames(frames.receive(), epoch));
            scope.spawn(|| self.read_host_clipboard(bulk_reader));
            scope.spawn(|| write_all(writer, outgoing));
            self.read_stream(reader, ui, epoch);
            // The scope waits for these threads: the writer ends with
            // its outbox, the others with the connection.
            self.clipboard_disconnected();
            *self.outbox.lock().unwrap() = None;
            self.close();
        });
        self.decoding.close();
        *self.live.lock().unwrap() = Live::default();
    }
}

/// The connection's writer thread: a write may wait for the path, and here it
/// holds nobody else up.
fn write_all(mut writer: Writer, outgoing: Receiver<Vec<u8>>) {
    for bytes in outgoing {
        if writer.write_all(&bytes).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
