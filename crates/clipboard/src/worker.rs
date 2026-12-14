//! The thread that owns the pasteboard.

use crate::board::{Board, Held};
use objc2::rc::autoreleasepool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// macOS has no notification for a copy, so the change count is polled.
const LOOK_EVERY: Duration = Duration::from_millis(400);

enum Ask<S> {
    Give(S),
    Put(String, S),
    /// `None` ends the watching.
    Watch(Option<S>),
}

/// What came of a request, or of watching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// What the clipboard holds: asked for, or just copied by the user.
    Text(String),
    /// There was no text to give.
    Nothing,
    TooLong,
    /// macOS does not let this app read the clipboard.
    Denied,
    /// Text of this many characters is on the clipboard now.
    Put(usize),
    /// macOS did not take the text.
    NotPut,
}

/// Dropping it ends the thread.
///
/// Every request says whose it is, and what comes of it is told with that: by
/// the time macOS lets a read through, somebody else may be asking. What no
/// longer holds by then, or when its turn comes, is dropped: the clipboard is
/// neither read nor replaced for it, and nothing is told.
pub struct Clipboard<S> {
    asks: Sender<Ask<S>>,
}

impl<S: Send + 'static> Clipboard<S> {
    /// `holds` says whether something is still to be done for somebody. Both
    /// are called on the clipboard's thread. While `tell` runs nothing else is
    /// done, so one that sends what it is told is never given more than it
    /// can send.
    pub fn start(
        holds: impl Fn(&S) -> bool + Send + 'static,
        tell: impl FnMut(&S, Told) + Send + 'static,
    ) -> Clipboard<S> {
        Clipboard::on(Board::open, holds, tell)
    }

    /// `start` on the pasteboard of this name instead of the one Copy and Paste
    /// use. For tests, which have to leave alone what the user has copied.
    pub fn start_named(
        name: String,
        holds: impl Fn(&S) -> bool + Send + 'static,
        tell: impl FnMut(&S, Told) + Send + 'static,
    ) -> Clipboard<S> {
        Clipboard::on(move || Board::named(&name), holds, tell)
    }

    fn on(
        open: impl FnOnce() -> Board + Send + 'static,
        holds: impl Fn(&S) -> bool + Send + 'static,
        tell: impl FnMut(&S, Told) + Send + 'static,
    ) -> Clipboard<S> {
        let (asks, asked) = mpsc::channel();
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || work(open(), asked, holds, tell))
            .expect("spawn clipboard thread");
        Clipboard { asks }
    }

    /// Tells what the clipboard holds.
    pub fn give(&self, whose: S) {
        let _ = self.asks.send(Ask::Give(whose));
    }

    /// Puts `text` on the clipboard.
    pub fn put(&self, text: String, whose: S) {
        let _ = self.asks.send(Ask::Put(text, whose));
    }

    /// From now on tells whatever the user copies, or with `None` no longer.
    /// What is on the clipboard already is not told.
    pub fn watch(&self, whose: Option<S>) {
        let _ = self.asks.send(Ask::Watch(whose));
    }
}

fn work<S>(mut board: Board, asked: Receiver<Ask<S>>, holds: impl Fn(&S) -> bool, mut tell: impl FnMut(&S, Told)) {
    // Looked at once more here, as a read may have taken minutes.
    let mut tell = |whose: &S, what: Told| {
        if holds(whose) {
            tell(whose, what);
        }
    };
    let mut watcher: Option<S> = None;
    loop {
        let ask = if watcher.is_some() {
            asked.recv_timeout(LOOK_EVERY)
        } else {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let done = autoreleasepool(|_| {
            match ask {
                Ok(Ask::Give(whose)) if holds(&whose) => tell(&whose, told(board.read())),
                Ok(Ask::Put(text, whose)) if holds(&whose) => {
                    let put = board.write(&text);
                    tell(&whose, if put { Told::Put(text.chars().count()) } else { Told::NotPut });
                }
                Ok(Ask::Give(_) | Ask::Put(..)) => {}
                Ok(Ask::Watch(whose)) => {
                    watcher = whose;
                    board.changed();
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(whose) = watcher.as_ref().filter(|whose| holds(whose)) {
                        // Pictures and files are copied too; nobody asked for
                        // those, so there is nothing to tell.
                        if let Some(held) = board.copied().filter(|held| *held != Held::Nothing) {
                            tell(whose, told(held));
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return true,
            }
            false
        });
        if done {
            return;
        }
    }
}

fn told(held: Held) -> Told {
    match held {
        Held::Text(text) => Told::Text(text),
        Held::Nothing => Told::Nothing,
        Held::TooLong => Told::TooLong,
        Held::Denied => Told::Denied,
    }
}

#[cfg(test)]
mod tests;
