//! What the viewer's user does on this Mac, input and clipboard alike, and that
//! none of it crosses a pause. Runs on the reader thread, which takes the
//! messages in the order they were sent.

use super::ask::Ask;
use super::clipboard::SharedClipboard;
use super::typing::Typing;
use crate::log;
use macremote_proto::Message;
use std::sync::mpsc::Sender;
use std::sync::Arc;

pub struct UserSide {
    typing: Arc<Typing>,
    clipboard: Arc<SharedClipboard>,
    /// To the session's loop, which does the rest of a pause.
    asks: Sender<Ask>,
    paused: bool,
}

impl UserSide {
    pub fn new(typing: Arc<Typing>, clipboard: Arc<SharedClipboard>, asks: Sender<Ask>) -> UserSide {
        UserSide { typing, clipboard, asks, paused: false }
    }

    /// Acts on `message`, or gives it back if it is about something else.
    pub fn take(&mut self, message: Message) -> Option<Message> {
        match message {
            Message::Pause { lock_screen } if !self.paused => {
                self.paused = true;
                self.typing.pause();
                let clipboard_sent = self.clipboard.pause();
                let _ = self.asks.send(Ask::Pause { lock_screen, clipboard_sent });
            }
            Message::Resume if self.paused => {
                self.paused = false;
                self.typing.resume();
                let _ = self.asks.send(Ask::Resume);
            }
            // Every text has its number, also one that is not wanted.
            Message::ClipboardComing => self.clipboard.coming.announced(),
            Message::Pause { .. } | Message::Resume => log::warn("ignoring a pause or resume out of turn"),
            Message::Input(_) | Message::RequestClipboard | Message::WatchClipboard { .. } if self.paused => {
                log::warn("ignoring input or a clipboard request during a pause");
            }
            Message::Input(event) => self.typing.event(event),
            Message::RequestClipboard => self.clipboard.give(),
            Message::WatchClipboard { on } => self.clipboard.watch(on),
            other => return Some(other),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::clipboard::tests::{private, A_WHILE};
    use super::super::typing::tests::{key, start, SOON};
    use super::*;
    use macremote_clipboard::Told;
    use std::sync::mpsc;

    const PAUSE: Message = Message::Pause { lock_screen: true };

    #[test]
    fn neither_input_nor_clipboard_crosses_a_pause() {
        let (typing, coming, doing) = start();
        let board = private(coming);
        let (asks, asked) = mpsc::channel();
        let mut side = UserSide::new(Arc::new(typing), board.shared.clone(), asks);

        board.user_copies("before");
        side.take(Message::RequestClipboard);
        assert_eq!(board.sent.recv_timeout(SOON), Ok(Message::Clipboard { text: "before".into() }));
        side.take(Message::WatchClipboard { on: true });
        side.take(Message::Input(key(1, 0)));
        assert_eq!(doing.recv_timeout(SOON), Ok(Some(1)));
        // Announced before the pause; it comes during it.
        side.take(Message::ClipboardComing);
        side.take(PAUSE);
        assert_eq!(doing.recv_timeout(SOON), Ok(None), "what was held is let go");
        assert!(matches!(asked.recv_timeout(SOON), Ok(Ask::Pause { lock_screen: true, clipboard_sent: 1 })));

        board.shared.put("late".into());
        side.take(Message::Input(key(2, 0)));
        side.take(Message::RequestClipboard);
        side.take(PAUSE);
        board.user_copies("during the pause");
        assert!(board.sent.recv_timeout(A_WHILE).is_err(), "neither asked for nor watched");
        assert_eq!(board.user_sees(), Told::Text("during the pause".into()));
        assert!(asked.try_recv().is_err(), "paused once");

        side.take(Message::Resume);
        assert!(matches!(asked.recv_timeout(SOON), Ok(Ask::Resume)));
        side.take(Message::Input(key(3, 0)));
        assert_eq!(doing.recv_timeout(SOON), Ok(Some(3)), "the second was never done");
        assert!(board.sent.recv_timeout(A_WHILE).is_err(), "watched only when asked again");
        side.take(Message::ClipboardComing);
        board.shared.put("after".into());
        assert!(board.user_gets("after"));
        side.take(Message::WatchClipboard { on: true });
        assert!(board.is_watched());
    }

    #[test]
    fn a_text_from_before_the_pause_that_comes_after_it_is_dropped() {
        let (typing, coming, _doing) = start();
        let board = private(coming);
        let mut side = UserSide::new(Arc::new(typing), board.shared.clone(), mpsc::channel().0);
        side.take(Message::ClipboardComing);
        side.take(PAUSE);
        side.take(Message::Resume);
        board.user_copies("the user's own");
        board.shared.put("late".into());
        assert_eq!(board.user_sees(), Told::Text("the user's own".into()));
    }

    #[test]
    fn what_is_about_the_video_is_given_back() {
        let (typing, coming, _doing) = start();
        let mut side = UserSide::new(Arc::new(typing), private(coming).shared, mpsc::channel().0);
        assert_eq!(side.take(Message::RequestKeyframe), Some(Message::RequestKeyframe));
    }
}
