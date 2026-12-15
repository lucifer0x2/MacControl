//! A paste may wait for its text for seconds (see `coming`), in which the window
//! can lose the keyboard. The check comes after the wait.

use super::super::coming::Coming;
use super::super::typing::{Hands, Typing};
use super::*;
use crate::input::fingers::Act;
use crate::window::fake::{identity, Fake, World, DRAFT, LETTER};
use crate::window::Point;
use macremote_proto::InputEvent;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

const SOON: Duration = Duration::from_secs(5);
const COMMAND: u32 = 0x10_0000;
const COMMAND_KEY: u16 = 55;
const V: u16 = 9;

struct Posted(Sender<Act>);

impl Post for Posted {
    fn post(&mut self, act: &Act) {
        let _ = self.0.send(*act);
    }
    fn pointer(&self) -> Point {
        Point { x: 0.0, y: 0.0 }
    }
}

/// The hands of the window in the place of the desktop's.
struct Adapter(OneWindow<Fake, Posted>);

impl Hands for Adapter {
    fn act(&mut self, event: InputEvent) {
        let InputEvent::Key { code, down, flags } = event else { panic!("{event:?}") };
        self.0.act(WindowInput { geometry: 0, event: WindowEvent::Key { code, down, flags } });
    }
    fn let_go(&mut self) {
        WindowHands::let_go(&mut self.0);
    }
}

fn key(code: u16, down: bool) -> Act {
    Act::Key { code, down, flags: if code == COMMAND_KEY && !down { 0 } else { COMMAND } }
}

/// Presses Command, then V while a text is still to come. `stolen` is whether
/// another window takes the focus before it does. Returns what was posted.
fn paste(stolen: bool) -> Vec<Act> {
    let (posted, posts): (_, Receiver<Act>) = mpsc::channel();
    let (coming, theft) = (Arc::new(Coming::default()), Arc::new(AtomicBool::new(false)));
    let happens = theft.clone();
    let hands = move || {
        let mut fake = Fake::new(World::new());
        fake.before = Box::new(move |_, world| {
            if happens.load(SeqCst) {
                world.raise(DRAFT);
            }
        });
        Adapter(OneWindow::new(identity(LETTER), Arc::default(), Box::new(|_| {}), fake, Posted(posted)))
    };
    let (typing, thread) = Typing::start(coming.clone(), hands).unwrap();
    let event = |code, down| match key(code, down) {
        Act::Key { code, down, flags } => InputEvent::Key { code, down, flags },
        _ => unreachable!(),
    };
    typing.event(event(COMMAND_KEY, true));
    let mut all = vec![posts.recv_timeout(SOON).unwrap()];
    coming.announced();
    for (code, down) in [(V, true), (V, false), (COMMAND_KEY, false)] {
        typing.event(event(code, down));
    }
    // V cannot be typed before the text is there, so this comes in between.
    theft.store(stolen, SeqCst);
    coming.done(coming.received().unwrap());
    while all.last() != Some(&key(COMMAND_KEY, false)) {
        all.push(posts.recv_timeout(SOON).unwrap());
    }
    drop(typing);
    thread.join().unwrap();
    all.extend(posts.try_iter());
    all
}

#[test]
fn a_paste_is_typed_once_its_text_is_there() {
    assert_eq!(paste(false), [key(COMMAND_KEY, true), key(V, true), key(V, false), key(COMMAND_KEY, false)]);
}

#[test]
fn a_paste_goes_nowhere_if_another_window_took_the_keyboard_while_it_waited() {
    assert_eq!(paste(true), [key(COMMAND_KEY, true), key(COMMAND_KEY, false)]);
}
