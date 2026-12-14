//! The host's clipboard for the viewer: given when asked for, or whenever
//! something is copied here once the viewer has switched that on, and
//! replaced by what the viewer sends. What it holds never goes into the log.

use super::coming::Coming;
use crate::log;
use macremote_clipboard::{Clipboard, Told};
use macremote_proto::{read_message, write_message, Message, NoClipboard};
use macremote_transport::{BulkReader, BulkWriter};
use std::sync::{Arc, Mutex, Weak};

/// One session's use of the clipboard. With it goes everything that was asked
/// for and not done yet, so that nothing of it reaches the next session.
pub struct SharedClipboard {
    /// What is done holds as long as the one thing it is done for.
    here: Clipboard<Weak<()>>,
    session: Arc<()>,
    /// A new one every time the viewer switches automatic sending on.
    watching: Mutex<Option<Arc<()>>>,
    pub coming: Arc<Coming>,
}

impl SharedClipboard {
    /// Answers go out on `writer`, from the clipboard's own thread.
    pub fn start(mut writer: BulkWriter) -> SharedClipboard {
        let coming = Arc::new(Coming::default());
        let arrived = coming.clone();
        let here = Clipboard::start(
            |whose: &Weak<()>| whose.strong_count() > 0,
            move |_, told| {
                let Some(answer) = answer(told) else { return arrived.arrived() };
                // A failed write is left for the reader thread to notice.
                let _ = write_message(&mut writer, &answer);
            },
        );
        SharedClipboard { here, session: Arc::default(), watching: Mutex::default(), coming }
    }

    pub fn give(&self) {
        self.here.give(Arc::downgrade(&self.session));
    }

    pub fn watch(&self, on: bool) {
        log::info(&format!("clipboard: the viewer switched automatic sending {}", if on { "on" } else { "off" }));
        let watching: Option<Arc<()>> = on.then(Arc::default);
        let whose = watching.as_ref().map(Arc::downgrade);
        *self.watching.lock().unwrap() = watching;
        self.here.watch(whose);
    }

    /// Takes the viewer's texts until the connection ends.
    pub fn take_from(&self, mut reader: BulkReader) {
        loop {
            match read_message(&mut reader) {
                Ok(Message::Clipboard { text }) => self.here.put(text, Arc::downgrade(&self.session)),
                Ok(_) => log::warn("clipboard: ignoring a message that does not belong here"),
                Err(_) => return,
            }
        }
    }
}

/// What to tell the viewer; nothing when it was a text of the viewer's own
/// that has been dealt with.
fn answer(told: Told) -> Option<Message> {
    Some(match told {
        Told::Text(text) => {
            log::info(&format!("clipboard: sending {} bytes", text.len()));
            Message::Clipboard { text }
        }
        Told::Put(characters) => {
            log::info(&format!("clipboard: {characters} characters from the viewer"));
            return None;
        }
        Told::NotPut => {
            log::warn("clipboard: macOS did not take the viewer's text");
            return None;
        }
        Told::Nothing => Message::NoClipboard(NoClipboard::Nothing),
        Told::TooLong => Message::NoClipboard(NoClipboard::TooLong),
        Told::Denied => {
            log::warn("clipboard: macOS does not let this app read it (Privacy & Security, Paste from Other Apps)");
            Message::NoClipboard(NoClipboard::Denied)
        }
    })
}
