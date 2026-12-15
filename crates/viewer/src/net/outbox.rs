//! One connection's way to its host, and what that host still has to answer.

use macremote_proto::{write_message, Message, ViewKey};
use std::io::Write;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// What leads to one host, as long as the connection lasts.
#[derive(Clone)]
pub(super) struct Way {
    /// Encoded messages for the writer thread, which ends with the last of these.
    messages: Sender<Vec<u8>>,
    /// For the clipboard's text, which would hold up the messages.
    bulk: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl Way {
    pub fn new(messages: Sender<Vec<u8>>, bulk: impl Write + Send + 'static) -> Way {
        Way { messages, bulk: Arc::new(Mutex::new(Box::new(bulk))) }
    }

    /// Returns at once. A failed write is left for the reader thread to notice.
    pub fn send(&self, message: &Message) {
        let _ = self.messages.send(message.encode());
    }
}

/// The link holds it from the start of the connection, or from the end of a
/// pause, to the next pause or the end. Whoever has to wait for something first
/// keeps a `Weak`: what they send then reaches the host it was meant for, and
/// in the stretch it was meant for, or nobody.
///
/// In a session with views each of them has one of its own as well, from its
/// start to its stop, for what is said about that view.
pub(super) struct Outbox {
    /// `None` once it is closed.
    way: Mutex<Option<Way>>,
    /// Goes around every message.
    view: Option<ViewKey>,
    /// Requests for the clipboard that the host has not answered yet.
    clipboard_requests: Mutex<u32>,
}

impl Outbox {
    pub fn new(way: Way) -> Arc<Outbox> {
        Outbox::with(way, None)
    }

    /// For the messages about one view.
    pub fn about(view: ViewKey, way: Way) -> Arc<Outbox> {
        Outbox::with(way, Some(view))
    }

    fn with(way: Way, view: Option<ViewKey>) -> Arc<Outbox> {
        Arc::new(Outbox { way: Mutex::new(Some(way)), view, clipboard_requests: Mutex::new(0) })
    }

    pub fn view(&self) -> Option<ViewKey> {
        self.view
    }

    /// Nothing leaves through it after this, whoever still holds it.
    pub fn close(&self) {
        *self.way.lock().unwrap() = None;
    }

    pub fn is_open(&self) -> bool {
        self.way.lock().unwrap().is_some()
    }

    /// Returns at once.
    pub fn send(&self, message: &Message) {
        if let Some(way) = self.way.lock().unwrap().as_ref() {
            match self.view {
                Some(view) => way.send(&message.clone().in_view(view)),
                None => way.send(message),
            }
        }
    }

    /// Blocks until the host has the text or the connection is over, and
    /// returns whether the host has it. The messages sent from now on do not
    /// wait, so the host is told first that a text is on its way: the two go
    /// together, as the host counts both.
    pub fn send_clipboard(&self, text: String) -> bool {
        let bulk = match self.way.lock().unwrap().as_ref() {
            Some(way) => {
                way.send(&Message::ClipboardComing);
                way.bulk.clone()
            }
            None => return false,
        };
        let sent = write_message(&mut *bulk.lock().unwrap(), &Message::Clipboard { text }).is_ok();
        sent && self.is_open()
    }

    pub fn request_clipboard(&self) {
        *self.clipboard_requests.lock().unwrap() += 1;
        self.send(&Message::RequestClipboard);
    }

    /// The host sent its clipboard, or why it does not. Says whether a request
    /// was waiting for that; the host answers every one of them.
    pub fn clipboard_answered(&self) -> bool {
        let mut waiting = self.clipboard_requests.lock().unwrap();
        let asked = *waiting > 0;
        *waiting = waiting.saturating_sub(1);
        asked
    }
}
