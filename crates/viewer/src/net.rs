//! The connection to the host. The reader thread waits for the user to name
//! a host (see `target`), opens the direct path to it, takes messages off the
//! stream and opens the path again when it drops (see `reach`);
//! while connected two more threads take the video off the datagrams (see
//! `receive`) and off the per-frame streams (see `frames`), whichever the
//! host uses, one takes in the host's clipboard, and another writes what the
//! others want sent, so that none of them ever waits for the network (the
//! clipboard's text apart, see `outbox`). A decoder thread for each view feeds
//! its video sink (see `decode`); the ticker sends feedback and refreshes the
//! status text (see `live`). What is shown, Desktop and remote windows, is in
//! `views`.

mod clipboard;
mod decode;
mod figures;
mod frames;
mod live;
mod outbox;
mod reach;
mod receive;
mod route;
mod serve;
mod signin;
mod standby;
mod target;
mod view;
mod views;

pub use route::{check_peer, Dial, Route, DEFAULT_REMOTE_COMMAND};
pub use standby::Standby;
pub use views::{
    Desktop, Listing, NotOpened, OpenWindow, RemoteWindow, Session, Suspension, WindowEnd, WindowList, WindowNews,
    MAX_OPEN_WINDOWS,
};

use crate::display::FrameSink;
use live::{Live, FEEDBACK_EVERY};
use macremote_proto::{MaxRes, Message};
use macremote_transport::Handle;
use outbox::Outbox;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use target::Target;
use view::{Ceiling, View};

/// What the network threads tell the user interface. Called off the main thread.
pub trait Ui: Send + Sync {
    /// The host's display size is known. With a host that knows views this
    /// comes whenever Desktop starts.
    fn hello(&self, width: u32, height: u32);
    fn status(&self, text: String);
    fn connected(&self, connected: bool);
    /// The host could not be reached, and no further attempt follows.
    fn failed(&self, error: String);
    /// The host lets this viewer in once the user has signed in at `url`.
    fn sign_in(&self, url: &str);
    /// `Link::standby` says something else than before.
    fn standby(&self) {}
    /// The host can only show Desktop, which the user has switched off. It is
    /// not connected, and no further attempt follows.
    fn views_missing(&self) {}
    /// `Link::desktop`, `Link::window_list` or `Link::open_windows` may say
    /// something else than before, or the host was locked or unlocked.
    fn views(&self) {}
    /// A remote window is gone from this Mac, though the user did not leave the
    /// host: `Disconnected` means that the connection was lost.
    fn window_ended(&self, _why: WindowEnd) {}
}

pub struct Link {
    target: Arc<Target>,
    /// For what does not come from a thread that was given it.
    ui: OnceLock<Arc<dyn Ui>>,
    /// `None` while not connected, and during a pause.
    outbox: Mutex<Option<Arc<Outbox>>>,
    handle: Mutex<Option<Handle>>,
    live: Mutex<Live>,
    /// The connection's video came on the stream or on streams of its own,
    /// so the datagram thread has nothing to ask the host for.
    video_elsewhere: AtomicBool,
    /// The picture of Desktop, and the only one of a session without views.
    desktop: Arc<View>,
    views: views::Shared,
    clipboard: clipboard::Shared,
    standby: standby::Shared,
}

impl Link {
    pub fn new() -> Arc<Link> {
        Arc::new(Link {
            target: Arc::default(),
            ui: OnceLock::new(),
            outbox: Mutex::new(None),
            handle: Mutex::new(None),
            live: Mutex::default(),
            video_elsewhere: AtomicBool::new(false),
            desktop: Arc::default(),
            views: Default::default(),
            clipboard: Default::default(),
            standby: Default::default(),
        })
    }

    /// Queues one message if connected and returns at once.
    fn send(&self, message: &Message) {
        if let Some(outbox) = self.outbox.lock().unwrap().as_ref() {
            outbox.send(message);
        }
    }

    fn tell_ui(&self, what: impl FnOnce(&dyn Ui)) {
        if let Some(ui) = self.ui.get() {
            what(&**ui);
        }
    }

    /// What the current connection's Desktop looked like, for measurement runs.
    pub fn summary(&self) -> String {
        self.desktop.figures.lock().unwrap().tracker.summary().to_string()
    }

    /// Connects to `route`, leaving the host it was connected to. With
    /// `retry` a failed first attempt is tried again like a lost connection;
    /// without, it is reported with `Ui::failed` and given up. Returns at once.
    ///
    /// Without Desktop (see `set_desktop`) the host has to know views.
    pub fn connect(&self, route: impl Dial + 'static, retry: bool) {
        self.target.set(Some(Arc::new(route)), retry);
        self.hang_up();
    }

    /// Leaves the host and stays unconnected. Returns at once.
    pub fn disconnect(&self) {
        self.target.set(None, false);
        self.hang_up();
    }

    /// Whether the user wants a host, connected or not. What was said of an
    /// attempt that has been given up is old news if so.
    pub fn wants_a_host(&self) -> bool {
        self.target.is_set()
    }

    /// Nothing goes to the host or comes from it any more. Returns at once;
    /// the reader thread then ends what is left of the connection.
    fn hang_up(&self) {
        self.standby_disconnected();
        self.views_disconnected();
        if let Some(handle) = self.handle.lock().unwrap().as_ref() {
            handle.hang_up();
        }
    }

    fn close_outbox(&self) {
        if let Some(outbox) = self.outbox.lock().unwrap().take() {
            outbox.close();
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

    /// The most resolution Desktop may have, and how many pixels it covers here.
    pub fn set_max_resolution(&self, cap: MaxRes, view_width: u16, view_height: u16) {
        let ceiling = Ceiling { cap, view_width, view_height };
        if self.desktop.set_ceiling(ceiling) {
            self.send_about_desktop(&ceiling.message());
        }
    }

    /// Without a `sink` the video is received and measured but not shown.
    pub fn start(self: &Arc<Self>, sink: Option<Box<dyn FrameSink>>, ui: Arc<dyn Ui>) {
        let _ = self.ui.set(ui.clone());
        self.start_clipboard();
        let desktop = self.desktop.clone();
        std::thread::Builder::new()
            .name("decoder".into())
            .spawn(move || desktop.decode_forever(sink))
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
}

#[cfg(test)]
mod tests;
