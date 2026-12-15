//! The reader thread: takes the viewer's messages in the order they were sent
//! and passes each to who it is about.

use super::ask::Ask;
use super::brake::Brake;
use super::remote::Remote;
use super::typing::{Event, Typing};
use super::user_side::UserSide;
use crate::log;
use macremote_proto::{read_message, Generations, Message, StartView, ViewKey};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// Who hears what is said about the video.
pub enum Pictures {
    One(Arc<Remote>),
    Views(Views),
}

/// The views as the viewer has asked for them so far. The session's loop may be
/// a little behind, or may have ended one by itself.
pub struct Views {
    typing: Arc<Typing>,
    asks: Sender<Ask>,
    brake: Arc<Brake>,
    generations: Generations,
    remotes: BTreeMap<u16, Arc<Remote>>,
    /// As `UserSide` has it, which passes a pause and its end on.
    paused: bool,
}

pub fn read_loop(mut reader: impl Read, mut user_side: UserSide, mut pictures: Pictures) {
    loop {
        let message = match read_message(&mut reader) {
            Ok(message) => message,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::UnexpectedEof {
                    log::warn(&format!("connection read failed: {error}"));
                }
                return;
            }
        };
        let left = match &mut pictures {
            Pictures::One(remote) => user_side.take(message).and_then(|message| remote.take(message)),
            Pictures::Views(views) => {
                match message {
                    Message::Pause { .. } => views.pause(true),
                    Message::Resume => views.pause(false),
                    _ => {}
                }
                // First, as input that is about no view counts for nothing here.
                views.take(message).and_then(|message| user_side.take(message))
            }
        };
        match left {
            None => {}
            // Not into the log with the rest: it may hold anything.
            Some(Message::Clipboard { .. }) => log::warn("clipboard: ignoring a text that came among the input"),
            Some(other) => log::warn(&format!("ignoring a host-to-viewer message from the viewer: {other:?}")),
        }
    }
}

impl Views {
    /// The session's loop eases `brake` for everything it was asked, see there.
    pub fn new(typing: Arc<Typing>, asks: Sender<Ask>, brake: Arc<Brake>) -> Views {
        let (generations, remotes) = (Generations::default(), BTreeMap::new());
        Views { typing, asks, brake, generations, remotes, paused: false }
    }

    /// Every view ends with a pause, and their input with them.
    fn pause(&mut self, paused: bool) {
        if std::mem::replace(&mut self.paused, paused) != paused {
            self.brake.ask();
        }
        if !paused {
            return;
        }
        self.typing.focus(None);
        let running: Vec<ViewKey> = self.remotes.keys().filter_map(|view| self.generations.current(*view)).collect();
        for key in running {
            self.forget(key);
        }
    }

    fn forget(&mut self, key: ViewKey) {
        if self.generations.stop(key).is_some() {
            self.remotes.remove(&key.view);
        }
    }

    /// Acts on `message`, or gives it back if it is about no view.
    fn take(&mut self, message: Message) -> Option<Message> {
        match message {
            Message::StartView(start) => self.start(start),
            Message::StopView(key) => {
                self.forget(key);
                self.ask(Ask::Stop(key));
            }
            Message::FocusView(key) => {
                let key = key.filter(|key| self.generations.is_current(*key));
                self.typing.focus(key);
                self.ask(Ask::Focus(key));
            }
            Message::ListWindows { request } => self.ask(Ask::List { request }),
            Message::View { key, message } => return self.about(key, *message),
            Message::Input(_) => log::warn("ignoring input that is for no view"),
            other => return Some(other),
        }
        None
    }

    fn start(&mut self, start: StartView) {
        if !self.generations.start(start.key) {
            return log::info(&format!("view {} has been started before", start.key));
        }
        let remote = Arc::new(Remote::default());
        remote.take(Message::MaxResolution {
            cap: start.cap,
            view_width: start.view_width,
            view_height: start.view_height,
        });
        self.remotes.insert(start.key.view, remote.clone());
        self.ask(Ask::Start(start, remote));
    }

    fn about(&mut self, key: ViewKey, message: Message) -> Option<Message> {
        // Otherwise it is about a generation that has ended, and dropped.
        let remote = self.remotes.get(&key.view).filter(|_| self.generations.is_current(key))?;
        match message {
            Message::Input(event) => _ = self.typing.input(key, Event::Desktop(event)),
            Message::WindowInput(input) => _ = self.typing.input(key, Event::Window(input)),
            Message::ResizeWindow { request, points } => self.typing.resize(key, request, points),
            Message::ListMenus { request } => self.typing.list_menus(key, request),
            Message::PressMenu { request, path, title } => self.typing.press_menu(key, request, path, title),
            other => return remote.take(other),
        }
        None
    }

    fn ask(&self, ask: Ask) {
        self.brake.ask();
        let _ = self.asks.send(ask);
    }
}

#[cfg(test)]
mod tests {
    use super::super::brake::MOST_ASKS;
    use super::super::clipboard::tests::private;
    use super::super::typing::tests::SOON;
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn nothing_more_is_read_while_too_much_is_unanswered() {
        const STOPS: usize = 10_000;
        let wire: Vec<u8> = (1..=STOPS as u32)
            .flat_map(|generation| Message::StopView(ViewKey { view: 9, generation }).encode())
            .collect();
        let (asks, asked) = mpsc::channel();
        let (typing, _) = Typing::without_views(Arc::default()).unwrap();
        let (typing, brake) = (Arc::new(typing), Arc::new(Brake::default()));
        let board = private(Arc::default());
        let user_side = UserSide::new(typing.clone(), board.shared.clone(), asks.clone());
        let pictures = Pictures::Views(Views::new(typing, asks, brake.clone()));
        let reading = std::thread::spawn(move || read_loop(&wire[..], user_side, pictures));
        for _ in 0..MOST_ASKS {
            asked.recv_timeout(SOON).unwrap();
        }
        assert!(asked.recv_timeout(Duration::from_millis(100)).is_err(), "it waits for the answers");
        brake.ease(3);
        for _ in 0..3 {
            asked.recv_timeout(SOON).unwrap();
        }
        assert!(asked.recv_timeout(Duration::from_millis(100)).is_err());
        // At the end of the session nobody is held up.
        brake.release();
        assert_eq!(asked.iter().count(), STOPS - MOST_ASKS - 3);
        reading.join().unwrap();
    }
}
