//! A clipboard that is out of reach for a while, though the session goes on:
//! behind a lock screen that the viewer does not even see.

use super::{SharedClipboard, Stretch, Whose};
use crate::log;
use macremote_proto::{write_message, Message, NoClipboard};
use std::sync::{Arc, MutexGuard};

impl SharedClipboard {
    /// From now on, or no longer, requests are turned down, texts from the
    /// viewer dropped, and what is copied here is not told. What was asked for
    /// before is still done. Automatic sending goes on afterwards by itself.
    pub fn suspend(&self, suspended: bool) {
        let mut stretch = self.stretch.lock().unwrap();
        if std::mem::replace(&mut stretch.suspended, suspended) == suspended {
            return;
        }
        log::info(if suspended { "clipboard: suspended" } else { "clipboard: in use again" });
        // A new one, so that what is just being read is not told any more.
        if let Some(watching) = &mut stretch.watching {
            *watching = Arc::default();
        }
        let watching = stretch.watching.as_ref().filter(|_| !suspended);
        // What was copied in between stays here: watching starts with what
        // comes next.
        self.here.watch(watching.map(|watching| Whose { holds: Arc::downgrade(watching), text: None }));
    }

    /// Says no. Every request has an answer, or the viewer would take the next
    /// one for it.
    pub(super) fn refuse(&self, mut stretch: MutexGuard<'_, Stretch>) {
        stretch.sent += 1;
        drop(stretch);
        let mut owed = self.refusals.lock().unwrap();
        *owed += 1;
        if *owed > 1 {
            return; // the thread that is at it sees to this one as well
        }
        let (writer, refusals) = (self.writer.clone(), self.refusals.clone());
        // Not here: this is the reader thread, and an earlier answer may be
        // long. Nor on the clipboard's, which macOS may hold up.
        let refusing = std::thread::Builder::new().name("refusal".into()).spawn(move || loop {
            let _ = write_message(&mut *writer.lock().unwrap(), &Message::NoClipboard(NoClipboard::Denied));
            let mut owed = refusals.lock().unwrap();
            *owed -= 1;
            if *owed == 0 {
                break;
            }
        });
        if let Err(error) = refusing {
            *owed = 0;
            log::warn(&format!("clipboard: no answer to a request: {error}"));
        }
    }
}
