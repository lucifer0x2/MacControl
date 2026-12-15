//! The host's clipboard for the viewer: given when asked for, or whenever
//! something is copied here once the viewer has switched that on, and
//! replaced by what the viewer sends. What it holds never goes into the log.

mod refusal;

use super::coming::Coming;
use crate::log;
use macremote_clipboard::{Clipboard, Told};
use macremote_proto::{read_message, write_message, Message, NoClipboard};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, Weak};

/// What something is done for. It is done only as long as that one thing holds.
struct Whose {
    holds: Weak<()>,
    /// The number of the viewer's text it is about, if it is about one.
    text: Option<u64>,
}

/// From the start of the session, or from a pause, to the next pause.
#[derive(Default)]
struct Stretch {
    holds: Arc<()>,
    /// A new one every time the viewer switches automatic sending on.
    watching: Option<Arc<()>>,
    /// Messages the viewer was sent in the whole session.
    sent: u32,
    /// Nothing is given, watched or replaced for now, see `suspend`.
    suspended: bool,
}

impl Stretch {
    fn whose(&self, text: Option<u64>) -> Whose {
        Whose { holds: Arc::downgrade(&self.holds), text }
    }
}

/// One session's use of the clipboard. With it goes everything that was asked
/// for and not done yet, so that nothing of it reaches the next session.
pub struct SharedClipboard {
    here: Clipboard<Whose>,
    /// Nobody else keeps it: the clipboard's thread goes on for as long as macOS
    /// holds up a read, and what waits behind that must not hold by then.
    stretch: Arc<Mutex<Stretch>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    /// Requests that are still to be turned down.
    refusals: Arc<Mutex<u64>>,
    pub coming: Arc<Coming>,
}

impl SharedClipboard {
    /// Answers go out on `writer`, from the clipboard's own thread. `board` is
    /// the name of a pasteboard to use instead of the user's.
    pub fn on(board: Option<String>, writer: impl Write + Send + 'static, coming: Arc<Coming>) -> SharedClipboard {
        let stretch: Arc<Mutex<Stretch>> = Arc::default();
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(writer)));
        let answers = writer.clone();
        let (sending, waiting) = (Arc::downgrade(&stretch), coming.clone());
        let holds = |whose: &Whose| whose.holds.strong_count() > 0;
        let tell = move |whose: &Whose, told| match (answer(told), whose.text) {
            (None, Some(text)) => waiting.done(text),
            (None, None) => {}
            (Some(answer), _) => {
                let counted = sending.upgrade().is_some_and(|stretch| {
                    let mut stretch = stretch.lock().unwrap();
                    // Looked at once more: what `pause` did not count is not sent.
                    let current = holds(whose);
                    stretch.sent += current as u32;
                    current
                });
                if counted {
                    // A failed write is left for the reader thread to notice.
                    let _ = write_message(&mut *answers.lock().unwrap(), &answer);
                }
            }
        };
        let here = match board {
            Some(name) => Clipboard::start_named(name, holds, tell),
            None => Clipboard::start(holds, tell),
        };
        SharedClipboard { here, stretch, writer, refusals: Arc::default(), coming }
    }

    pub fn give(&self) {
        let stretch = self.stretch.lock().unwrap();
        if stretch.suspended {
            return self.refuse(stretch);
        }
        self.here.give(stretch.whose(None));
    }

    pub fn watch(&self, on: bool) {
        log::info(&format!("clipboard: the viewer switched automatic sending {}", if on { "on" } else { "off" }));
        let watching: Option<Arc<()>> = on.then(Arc::default);
        let whose = watching.as_ref().map(|watching| Whose { holds: Arc::downgrade(watching), text: None });
        let mut stretch = self.stretch.lock().unwrap();
        stretch.watching = watching;
        if !stretch.suspended {
            self.here.watch(whose);
        }
    }

    /// Whatever was asked for and not done yet is dropped, and nothing is
    /// watched until the viewer asks again. Returns how many messages the
    /// viewer was sent so far, the one being written included. `coming` has to
    /// be paused by then, see `put`.
    pub fn pause(&self) -> u32 {
        let mut stretch = self.stretch.lock().unwrap();
        *stretch = Stretch { sent: stretch.sent, suspended: stretch.suspended, ..Stretch::default() };
        // Nothing more would be told anyway; this ends the polling as well.
        self.here.watch(None);
        stretch.sent
    }

    /// The viewer's next text has come.
    pub fn put(&self, text: String) {
        let whose = {
            // Held for both: a text that `coming` lets in just before a pause
            // belongs to the stretch that this pause ends, not to the next one.
            let stretch = self.stretch.lock().unwrap();
            let number = self.coming.received();
            if let Some(number) = number.filter(|_| stretch.suspended) {
                // Dropped, and no paste waits for it.
                return self.coming.done(number);
            }
            number.map(|number| stretch.whose(Some(number)))
        };
        if let Some(whose) = whose {
            self.here.put(text, whose);
        }
    }

    /// Takes the viewer's texts until the connection ends.
    pub fn take_from(&self, mut reader: impl Read) {
        loop {
            match read_message(&mut reader) {
                Ok(Message::Clipboard { text }) => self.put(text),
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

#[cfg(test)]
pub mod tests;
