//! Who is typed into, over the whole way from the viewer's message to the hands.

use super::*;
use crate::synthetic::Did;
use macremote_proto::{InputEvent, Size, WindowEvent, WindowInput};
use std::sync::mpsc::{self, Receiver};

struct Typist {
    session: Session,
    did: Receiver<Did>,
    desktop: ViewKey,
    window: ViewKey,
}

fn key(code: u16) -> InputEvent {
    InputEvent::Key { code, down: true, flags: 0 }
}

fn window_key(code: u16) -> WindowInput {
    WindowInput { geometry: 0, event: WindowEvent::Key { code, down: true, flags: 0 } }
}

impl Typist {
    fn new() -> Typist {
        let (tell, did) = mpsc::channel();
        let mut session = Session::with_views(mac().telling(tell), VideoMode::Stream);
        let desktop = session.start_desktop(1);
        let window = session.start_window(LETTER, view(1, 1));
        Typist { session, did, desktop, window }
    }

    fn focus(&self, key: Option<ViewKey>) {
        self.session.viewer.send(Message::FocusView(key));
    }

    fn desktop(&self, key: ViewKey, code: u16) {
        self.session.viewer.send(Message::Input(self::key(code)).in_view(key));
    }

    fn window(&self, key: ViewKey, code: u16) {
        self.session.viewer.send(Message::WindowInput(window_key(code)).in_view(key));
    }

    fn next(&self) -> Did {
        self.did.recv_timeout(SOON).expect("something is done")
    }
}

#[test]
fn input_goes_to_the_focused_view_alone() {
    let typist = Typist::new();
    let (desktop, window) = (typist.desktop, typist.window);
    typist.desktop(desktop, 1);
    typist.session.viewer.send(Message::Input(key(2)));
    typist.focus(Some(desktop));
    typist.window(window, 3);
    typist.desktop(desktop, 4);
    assert_eq!(typist.next(), Did::Desktop(key(4)), "nobody else had the focus");
    typist.focus(Some(window));
    typist.desktop(desktop, 5);
    typist.window(window, 6);
    assert_eq!(typist.next(), Did::DesktopLetGo);
    assert_eq!(typist.next(), Did::FocusGained(LETTER));
    assert_eq!(typist.next(), Did::Window(LETTER, window_key(6)));
    typist.focus(None);
    typist.window(window, 7);
    typist.focus(Some(desktop));
    typist.desktop(desktop, 8);
    assert_eq!(typist.next(), Did::WindowLetGo(LETTER));
    assert_eq!(typist.next(), Did::Desktop(key(8)));
    typist.session.end();
}

#[test]
fn a_stop_lets_go_before_it_is_answered_and_the_next_generation_starts_clean() {
    let mut typist = Typist::new();
    let (desktop, window) = (typist.desktop, typist.window);
    typist.focus(Some(desktop));
    typist.desktop(desktop, 1);
    assert_eq!(typist.next(), Did::Desktop(key(1)));
    typist.session.stop(desktop);
    let done: Vec<Did> = typist.did.try_iter().collect();
    assert!(!done.is_empty() && done.iter().all(|did| *did == Did::DesktopLetGo), "{done:?}");

    // What was meant for the stopped generation goes nowhere, also when the
    // view runs again.
    typist.desktop(desktop, 2);
    let again = typist.session.start_desktop(2);
    typist.focus(Some(desktop));
    typist.desktop(desktop, 3);
    typist.focus(Some(again));
    typist.desktop(desktop, 4);
    typist.desktop(again, 5);
    let next = typist.did.iter().find(|did| *did != Did::DesktopLetGo);
    assert_eq!(next, Some(Did::Desktop(key(5))));
    typist.session.viewer.frames(window, 1);
    typist.session.end();
}

#[test]
fn a_lock_and_a_pause_let_go_of_the_window() {
    let mut typist = Typist::new();
    let window = typist.window;
    typist.focus(Some(window));
    typist.window(window, 1);
    assert_eq!(typist.next(), Did::FocusGained(LETTER));
    assert_eq!(typist.next(), Did::Window(LETTER, window_key(1)));
    typist.session.mac.with(|world| world.locked = true);
    assert_eq!(typist.session.stopped(window), StopReason::Locked);
    assert!(typist.did.try_iter().any(|did| did == Did::WindowLetGo(LETTER)));
    typist.window(window, 2);

    typist.session.mac.with(|world| world.locked = false);
    typist.session.viewer.message("the unlock", |_, message| match message {
        Message::State { locked: false, .. } => Some(()),
        _ => None,
    });
    let again = typist.session.start_window(LETTER, view(1, 2));
    typist.focus(Some(again));
    typist.window(again, 3);
    assert_eq!(typist.did.iter().find(|did| !matches!(did, Did::WindowLetGo(_))), Some(Did::FocusGained(LETTER)));
    assert_eq!(typist.next(), Did::Window(LETTER, window_key(3)));
    typist.session.viewer.send(Message::Pause { lock_screen: false });
    typist.window(again, 4);
    typist.session.viewer.message("the pause", |_, message| matches!(message, Message::Paused { .. }).then_some(()));
    let done: Vec<Did> = typist.did.try_iter().collect();
    assert!(
        done.contains(&Did::WindowLetGo(LETTER)) && !done.contains(&Did::Window(LETTER, window_key(4))),
        "{done:?}"
    );
    typist.session.end();
}

#[test]
fn a_window_can_be_resized_without_the_focus() {
    let typist = Typist::new();
    typist.focus(Some(typist.desktop));
    let points = Size::new(300, 200).unwrap();
    typist.session.viewer.send(Message::ResizeWindow { request: 4, points }.in_view(typist.window));
    assert_eq!(typist.next(), Did::Resize(LETTER, points));
    typist.session.end();
}
