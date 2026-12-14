//! One connection's way to its host, and what that host still has to answer.

use macremote_proto::{write_message, Message};
use std::io::Write;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// The link holds it while the connection lasts. Whoever has to wait for
/// something first keeps a `Weak`: what they send then reaches the host it was
/// meant for or nobody, never the host of the next connection.
pub(super) struct Outbox {
    /// Encoded messages for the writer thread, which ends with this.
    messages: Sender<Vec<u8>>,
    /// For the clipboard's text, which would hold up the messages.
    bulk: Mutex<Box<dyn Write + Send>>,
    /// Requests for the clipboard that the host has not answered yet.
    clipboard_requests: Mutex<u32>,
}

impl Outbox {
    pub fn new(messages: Sender<Vec<u8>>, bulk: impl Write + Send + 'static) -> Arc<Outbox> {
        Arc::new(Outbox { messages, bulk: Mutex::new(Box::new(bulk)), clipboard_requests: Mutex::new(0) })
    }

    /// Returns at once. A failed write is left for the reader thread to notice.
    pub fn send(&self, message: &Message) {
        let _ = self.messages.send(message.encode());
    }

    /// Blocks until the host has the text or the connection is over, and
    /// returns whether the host has it. The messages sent from now on do not
    /// wait, so the host is told first that a text is on its way.
    pub fn send_clipboard(&self, text: String) -> bool {
        self.send(&Message::ClipboardComing);
        write_message(&mut *self.bulk.lock().unwrap(), &Message::Clipboard { text }).is_ok()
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
