//! A window and the desktop side by side, on the real thread that does all input.
//! The window is one of a made-up Mac, on which real time passes.

use super::super::coming::Coming;
use super::super::typing::{Event, Hands, Typing, ViewHands};
use super::*;
use crate::window::fake::{identity, Fake, LETTER};
use crate::window::Point;
use macremote_proto::{InputEvent, ViewKey};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

pub const DESKTOP: ViewKey = ViewKey { view: 0, generation: 1 };
pub const WINDOW: ViewKey = ViewKey { view: 1, generation: 1 };
pub const SOON: Duration = Duration::from_secs(20);
/// What was done where, and when.
pub type Done = (Instant, ViewKey, Act);

struct Posted(Sender<Done>);

impl Post for Posted {
    fn post(&mut self, act: &Act) {
        let _ = self.0.send((Instant::now(), WINDOW, *act));
    }
    fn pointer(&self) -> Point {
        Point { x: 0.0, y: 0.0 }
    }
}

/// The desktop's hands take everything, and hold nothing.
struct Desktop(Sender<Done>);

impl Hands for Desktop {
    fn act(&mut self, event: InputEvent) {
        let InputEvent::Key { code, down, flags } = event else { panic!("{event:?}") };
        let _ = self.0.send((Instant::now(), DESKTOP, Act::Key { code, down, flags }));
    }
    fn let_go(&mut self) {}
}

pub struct Test {
    pub typing: Typing,
    pub coming: Arc<Coming>,
    pub note: Sender<Done>,
    pub done: Receiver<Done>,
}

impl Test {
    /// With the desktop open, and the window on the Mac that `fake` makes.
    pub fn new(fake: impl FnOnce() -> Fake + Send + 'static) -> Test {
        let coming = Arc::new(Coming::default());
        let (typing, _) = Typing::without_views(coming.clone()).unwrap();
        let (note, done) = mpsc::channel();
        let test = Test { typing, coming, note, done };
        let note = test.note.clone();
        test.typing.open(DESKTOP, move || ViewHands::Desktop(Box::new(Desktop(note))));
        test.open(fake);
        test
    }

    pub fn open(&self, fake: impl FnOnce() -> Fake + Send + 'static) {
        let note = self.note.clone();
        self.typing.open(WINDOW, move || {
            let geometry = Arc::new(CurrentGeometry::default());
            geometry.set(Geometry { number: 0, points: macremote_proto::Size::new(400, 300).unwrap() });
            let hands = OneWindow::new(identity(LETTER), geometry, Box::new(|_| {}), fake(), Posted(note));
            ViewHands::Window(Box::new(hands))
        });
    }

    pub fn window(&self, event: WindowEvent) -> bool {
        self.typing.input(WINDOW, Event::Window(WindowInput { geometry: 0, event }))
    }

    pub fn pointer(&self, x: f32, buttons: u8, clicks: u8) {
        self.window(WindowEvent::Pointer { x, y: 0.5, buttons, clicks });
    }

    pub fn key(&self, code: u16, down: bool) {
        self.window(WindowEvent::Key { code, down, flags: 0 });
    }

    pub fn desktop_key(&self, code: u16) {
        self.typing.input(DESKTOP, Event::Desktop(InputEvent::Key { code, down: true, flags: 0 }));
    }

    pub fn next(&self) -> Done {
        self.done.recv_timeout(SOON).expect("something is done")
    }

    /// Everything there is but for moves, once nothing more comes.
    pub fn rest(&self) -> Vec<Act> {
        let more = || self.done.recv_timeout(Duration::from_millis(700)).ok();
        std::iter::from_fn(more).map(|(_, _, act)| act).filter(|act| !matches!(act, Act::Move { .. })).collect()
    }
}

pub fn typed(code: u16, down: bool) -> Act {
    Act::Key { code, down, flags: 0 }
}
