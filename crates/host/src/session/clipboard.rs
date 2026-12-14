//! The host's clipboard for the viewer: given when asked for, or whenever
//! something is copied here once the viewer has switched that on, and
//! replaced by what the viewer sends. What it holds never goes into the log.

use super::outgoing::{Outgoing, Queue};
use crate::log;
use macremote_clipboard::{Clipboard, Told};
use macremote_proto::{Message, NoClipboard};
use std::sync::Arc;

/// Answers go out on `queue`. Ends when dropped.
pub fn start(queue: Arc<Queue>) -> Clipboard {
    Clipboard::start(move |told| {
        let answer = match told {
            Told::Text(text) => {
                log::info(&format!("clipboard: sending {} bytes", text.len()));
                Message::Clipboard { text }
            }
            Told::Put(characters) => {
                log::info(&format!("clipboard: {characters} characters from the viewer"));
                return;
            }
            Told::Nothing => Message::NoClipboard(NoClipboard::Nothing),
            Told::TooLong => Message::NoClipboard(NoClipboard::TooLong),
            Told::Denied => {
                log::warn("clipboard: macOS does not let this app read it (Privacy & Security, Paste from Other Apps)");
                Message::NoClipboard(NoClipboard::Denied)
            }
        };
        queue.push(Outgoing::Message(answer.encode()));
    })
}
