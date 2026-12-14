//! The thread that owns the pasteboard.

use crate::board::{Board, Held};
use objc2::rc::autoreleasepool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

/// macOS has no notification for a copy, so the change count is polled.
const LOOK_EVERY: Duration = Duration::from_millis(400);

enum Ask {
    Give,
    Put(String),
    Watch(bool),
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
}

/// Dropping it ends the thread.
pub struct Clipboard {
    asks: Sender<Ask>,
}

impl Clipboard {
    /// `tell` is called on the clipboard's thread.
    pub fn start(tell: impl Fn(Told) + Send + 'static) -> Clipboard {
        Clipboard::on(Board::open, tell)
    }

    fn on(open: impl FnOnce() -> Board + Send + 'static, tell: impl Fn(Told) + Send + 'static) -> Clipboard {
        let (asks, asked) = mpsc::channel();
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || work(open(), asked, tell))
            .expect("spawn clipboard thread");
        Clipboard { asks }
    }

    /// Tells what the clipboard holds.
    pub fn give(&self) {
        let _ = self.asks.send(Ask::Give);
    }

    /// Puts `text` on the clipboard.
    pub fn put(&self, text: String) {
        let _ = self.asks.send(Ask::Put(text));
    }

    /// From now on, or no longer, tells whatever the user copies. What is on
    /// the clipboard already is not told.
    pub fn watch(&self, on: bool) {
        let _ = self.asks.send(Ask::Watch(on));
    }
}

fn work(mut board: Board, asked: Receiver<Ask>, tell: impl Fn(Told)) {
    let mut watching = false;
    loop {
        let ask = if watching {
            asked.recv_timeout(LOOK_EVERY)
        } else {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let done = autoreleasepool(|_| {
            match ask {
                Ok(Ask::Give) => tell(told(board.read())),
                Ok(Ask::Put(text)) => {
                    if board.write(&text) {
                        tell(Told::Put(text.chars().count()));
                    }
                }
                Ok(Ask::Watch(on)) => {
                    watching = on;
                    board.changed();
                }
                Err(RecvTimeoutError::Timeout) => {
                    if board.changed() && !board.concealed() {
                        // Pictures and files are copied too; nobody asked
                        // for those, so there is nothing to tell.
                        match board.read() {
                            Held::Nothing => {}
                            held => tell(told(held)),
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
mod tests {
    use super::*;
    use crate::board::tests::{mark_concealed, private};

    const SOON: Duration = Duration::from_secs(5);
    const A_WHILE: Duration = Duration::from_millis(1000);

    /// Moves a board to the thread that will own it.
    struct Moved(Board);
    // SAFETY: the test hands it over and does not keep it.
    unsafe impl Send for Moved {}

    fn start() -> (Clipboard, Board, Receiver<Told>) {
        let (ours, user) = private();
        let ours = Moved(ours);
        let (sender, told) = mpsc::channel();
        let open = move || {
            let whole = ours;
            whole.0
        };
        (Clipboard::on(open, move |what| drop(sender.send(what))), user, told)
    }

    #[test]
    fn it_gives_and_takes_text_when_asked() {
        let (clipboard, mut user, told) = start();
        clipboard.give();
        assert_eq!(told.recv_timeout(SOON), Ok(Told::Nothing));
        user.write("copied here");
        assert!(told.recv_timeout(A_WHILE).is_err(), "nobody asked");
        clipboard.give();
        assert_eq!(told.recv_timeout(SOON), Ok(Told::Text("copied here".into())));
        clipboard.put("từ xa".into());
        assert_eq!(told.recv_timeout(SOON), Ok(Told::Put(5)));
        assert_eq!(user.read(), Held::Text("từ xa".into()));
    }

    #[test]
    fn watching_tells_new_copies_but_neither_old_ones_nor_its_own_nor_passwords() {
        let (clipboard, mut user, told) = start();
        user.write("before");
        clipboard.watch(true);
        assert!(told.recv_timeout(A_WHILE).is_err(), "what was there already");
        user.write("after");
        assert_eq!(told.recv_timeout(SOON), Ok(Told::Text("after".into())));
        clipboard.put("from the other side".into());
        assert_eq!(told.recv_timeout(SOON), Ok(Told::Put(19)));
        assert!(told.recv_timeout(A_WHILE).is_err(), "an echo");
        user.write("hunter2");
        mark_concealed(&user);
        assert!(told.recv_timeout(A_WHILE).is_err(), "a password");
        clipboard.watch(false);
        user.write("later");
        assert!(told.recv_timeout(A_WHILE).is_err(), "no longer watching");
    }

    #[test]
    fn the_thread_ends_with_its_handle() {
        let (clipboard, _user, told) = start();
        clipboard.watch(true);
        drop(clipboard);
        assert_eq!(told.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected));
    }
}
