//! Input for several views, of which one at a time has the focus.

use super::super::hands::{Report, Reports};
use super::tests::{key, SOON};
use super::*;
use macremote_proto::WindowEvent;
use objc2_core_graphics::CGEventFlags;
use std::time::Duration;

const DESKTOP: ViewKey = ViewKey { view: 0, generation: 1 };
const WINDOW: ViewKey = ViewKey { view: 1, generation: 1 };
const COMMAND: u32 = CGEventFlags::MaskCommand.0 as u32;
const SHORT: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Did {
    Key(ViewKey, u16),
    LetGo(ViewKey),
    Focus(ViewKey),
    Resize(ViewKey, u32),
    Look(ViewKey),
}

struct Noting(ViewKey, Sender<Did>, Reports);

impl Noting {
    fn note(&self, did: Did) {
        let _ = self.1.send(did);
    }
}

impl Hands for Noting {
    fn act(&mut self, event: InputEvent) {
        let InputEvent::Key { code, .. } = event else { panic!("{event:?}") };
        self.note(Did::Key(self.0, code));
    }
    fn let_go(&mut self) {
        self.note(Did::LetGo(self.0));
    }
}

impl WindowHands for Noting {
    fn act(&mut self, input: WindowInput) {
        let WindowEvent::Key { code, .. } = input.event else { panic!("{input:?}") };
        self.note(Did::Key(self.0, code));
    }
    fn let_go(&mut self) {
        self.note(Did::LetGo(self.0));
    }
    fn focus_gained(&mut self) {
        self.note(Did::Focus(self.0));
    }
    fn resize(&mut self, request: u32, _points: Size) {
        self.note(Did::Resize(self.0, request));
        (self.2)(Report::Resized { request });
    }
    fn look(&mut self) {
        self.note(Did::Look(self.0));
    }
    fn menus(&mut self, request: u32) {
        (self.2)(Report::Menus { request, menus: Vec::new() });
    }
    fn press_menu(&mut self, request: u32, _path: &[u16], _title: &str) {
        (self.2)(Report::MenuPressed { request, outcome: macremote_proto::MenuOutcome::Changed });
    }
}

struct Test {
    typing: Typing,
    coming: Arc<Coming>,
    doing: Receiver<Did>,
    note: Sender<Did>,
}

impl Test {
    fn new() -> Test {
        let coming = Arc::new(Coming::default());
        let (note, doing) = mpsc::channel();
        let (typing, _) = Typing::without_views(coming.clone()).unwrap();
        Test { typing, coming, doing, note }
    }

    /// With Desktop and a window open.
    fn with_both() -> Test {
        let test = Test::new();
        test.open(DESKTOP);
        test.open(WINDOW);
        test
    }

    fn open(&self, view: ViewKey) {
        let note = self.note.clone();
        self.typing.open(view, move || {
            let noting = Noting(view, note, Box::new(|_| ()));
            if view.is_desktop() {
                ViewHands::Desktop(Box::new(noting))
            } else {
                ViewHands::Window(Box::new(noting))
            }
        });
    }

    fn press(&self, view: ViewKey, code: u16, flags: u32) -> bool {
        let event = WindowEvent::Key { code, down: true, flags };
        self.typing.input(
            view,
            if view.is_desktop() {
                Event::Desktop(key(code, flags))
            } else {
                Event::Window(WindowInput { geometry: 0, event })
            },
        )
    }

    /// The next thing that is done, but for looking.
    fn next(&self) -> Did {
        loop {
            match self.doing.recv_timeout(SOON).expect("something is done") {
                Did::Look(_) => {}
                did => return did,
            }
        }
    }
}

#[test]
fn only_the_view_with_the_focus_is_typed_into_and_only_in_its_generation() {
    let test = Test::with_both();
    assert!(!test.press(DESKTOP, 1, 0), "nobody has the focus yet");
    test.typing.focus(Some(WINDOW));
    assert_eq!(test.next(), Did::Focus(WINDOW));
    assert!(!test.press(DESKTOP, 2, 0));
    assert!(!test.press(ViewKey { generation: 2, ..WINDOW }, 3, 0));
    assert!(test.press(WINDOW, 4, 0));
    assert_eq!(test.next(), Did::Key(WINDOW, 4));
    test.typing.focus(None);
    assert_eq!(test.next(), Did::LetGo(WINDOW));
    assert!(!test.press(WINDOW, 5, 0));
}

#[test]
fn the_view_before_lets_go_before_the_next_one_does_anything() {
    let test = Test::with_both();
    test.typing.focus(Some(WINDOW));
    test.press(WINDOW, 1, 0);
    assert_eq!((test.next(), test.next()), (Did::Focus(WINDOW), Did::Key(WINDOW, 1)));
    test.typing.focus(Some(DESKTOP));
    test.press(DESKTOP, 2, 0);
    assert_eq!((test.next(), test.next()), (Did::LetGo(WINDOW), Did::Key(DESKTOP, 2)));
    test.typing.focus(Some(DESKTOP));
    test.press(DESKTOP, 3, 0);
    assert_eq!(test.next(), Did::Key(DESKTOP, 3), "the same focus again changes nothing");
}

#[test]
fn a_paste_that_still_waits_does_not_cross_a_change_of_the_focus() {
    let test = Test::with_both();
    test.typing.focus(Some(WINDOW));
    assert_eq!(test.next(), Did::Focus(WINDOW));
    test.coming.announced();
    test.press(WINDOW, 9, COMMAND);
    test.press(WINDOW, 10, 0);
    std::thread::sleep(SHORT);
    test.typing.focus(Some(DESKTOP));
    test.press(DESKTOP, 9, COMMAND);
    assert_eq!(test.next(), Did::LetGo(WINDOW));
    // The text was sent for whichever paste comes first, so this one waits too.
    std::thread::sleep(SHORT);
    assert!(!test.doing.try_iter().any(|did| matches!(did, Did::Key(..))));
    test.coming.done(test.coming.received().unwrap());
    assert_eq!(test.next(), Did::Key(DESKTOP, 9));
}

#[test]
fn closing_a_view_does_not_wait_for_a_paste_into_another() {
    let test = Test::with_both();
    test.typing.focus(Some(DESKTOP));
    test.press(DESKTOP, 1, 0);
    assert_eq!(test.next(), Did::Key(DESKTOP, 1));
    // As when the user turns Desktop off from the window.
    test.typing.focus(Some(WINDOW));
    test.coming.announced();
    test.press(WINDOW, 9, COMMAND);
    test.typing.close(DESKTOP);
    let done: Vec<Did> = test.doing.try_iter().collect();
    assert_eq!(done.first(), Some(&Did::LetGo(DESKTOP)), "it had let go when `close` returned");
    assert!(!done.contains(&Did::Key(WINDOW, 9)), "and the paste still waits: {done:?}");
    test.coming.done(test.coming.received().unwrap());
    loop {
        if test.next() == Did::Key(WINDOW, 9) {
            break;
        }
    }
}

#[test]
fn closing_a_view_in_the_back_drops_what_still_waits_for_it() {
    let test = Test::with_both();
    test.typing.focus(Some(DESKTOP));
    test.coming.announced();
    test.press(DESKTOP, 9, COMMAND);
    std::thread::sleep(SHORT);
    test.typing.resize(WINDOW, 7, Size::new(5, 5).unwrap());
    test.typing.close(WINDOW);
    test.coming.done(test.coming.received().unwrap());
    assert_eq!(test.next(), Did::Key(DESKTOP, 9));
    std::thread::sleep(SHORT);
    let after: Vec<Did> = test.doing.try_iter().collect();
    assert!(!after.contains(&Did::Resize(WINDOW, 7)), "the window was resized after it was closed: {after:?}");
}

#[test]
fn closing_the_focused_view_ends_its_paste_and_lets_go() {
    let test = Test::with_both();
    test.typing.focus(Some(WINDOW));
    assert_eq!(test.next(), Did::Focus(WINDOW));
    test.coming.announced();
    test.press(WINDOW, 9, COMMAND);
    test.typing.close(WINDOW);
    let done: Vec<Did> = test.doing.try_iter().filter(|did| !matches!(did, Did::Look(_))).collect();
    assert_eq!(done.first(), Some(&Did::LetGo(WINDOW)), "{done:?}");
    assert!(!test.press(WINDOW, 1, 0));
    // Nothing is left of it when a new generation opens.
    let again = ViewKey { generation: 2, ..WINDOW };
    test.open(again);
    test.typing.focus(Some(again));
    loop {
        match test.next() {
            Did::LetGo(view) => assert_eq!(view, WINDOW),
            did => break assert_eq!(did, Did::Focus(again)),
        }
    }
}

#[test]
fn a_view_that_opens_after_it_got_the_focus_has_it() {
    let test = Test::new();
    test.typing.focus(Some(WINDOW));
    test.press(WINDOW, 1, 0);
    test.open(WINDOW);
    assert_eq!(test.next(), Did::Focus(WINDOW));
    test.press(WINDOW, 2, 0);
    assert_eq!(test.next(), Did::Key(WINDOW, 2), "what came before it was open went nowhere");
}

#[test]
fn windows_are_resized_and_looked_after_without_the_focus() {
    let test = Test::with_both();
    test.typing.focus(Some(DESKTOP));
    test.typing.resize(WINDOW, 7, Size::new(5, 5).unwrap());
    test.typing.resize(DESKTOP, 8, Size::new(5, 5).unwrap());
    assert_eq!(test.next(), Did::Resize(WINDOW, 7));
    let looks = || loop {
        if test.doing.recv_timeout(SOON).unwrap() == Did::Look(WINDOW) {
            break;
        }
    };
    looks();
    looks();
}

#[test]
fn a_pause_lets_go_of_everything_and_leaves_the_focus() {
    let test = Test::with_both();
    test.typing.focus(Some(WINDOW));
    test.press(WINDOW, 1, 0);
    test.typing.pause();
    let done: Vec<Did> = test.doing.try_iter().collect();
    assert!(done.contains(&Did::LetGo(WINDOW)), "{done:?}");
    test.typing.resume();
    test.press(WINDOW, 2, 0);
    while test.next() != Did::Key(WINDOW, 2) {}
}
