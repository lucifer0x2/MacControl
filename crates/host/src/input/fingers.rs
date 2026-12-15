//! What is pressed on this Mac on behalf of one view, and what has to be posted
//! for the next change of it. Where an event goes is decided before it gets here.

use crate::window::Point;
use macremote_proto::buttons;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

const BUTTONS: [(u8, Button); 3] =
    [(buttons::LEFT, Button::Left), (buttons::RIGHT, Button::Right), (buttons::MIDDLE, Button::Middle)];

/// One event as it is posted, in global coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Key {
        code: u16,
        down: bool,
        flags: u32,
    },
    /// A drag if a button is held. `by` is how far the pointer came, in points.
    Move {
        at: Point,
        by: (i64, i64),
        held: Option<Button>,
    },
    Button {
        button: Button,
        down: bool,
        at: Point,
        by: (i64, i64),
        clicks: u8,
    },
    /// Goes to what is under the pointer; with `at` the event says so too.
    Scroll {
        at: Option<Point>,
        dx: f32,
        dy: f32,
        precise: bool,
    },
}

impl Act {
    /// Whether it only lets go of something.
    pub fn lets_go(&self) -> bool {
        matches!(self, Act::Key { down: false, .. } | Act::Button { down: false, .. })
    }
}

/// What events are posted with.
pub trait Post {
    fn post(&mut self, act: &Act);
    /// Where the pointer is now, which is not always where it was last sent.
    fn pointer(&self) -> Point;
}

pub struct Fingers<P> {
    post: P,
    /// Keys that are down, in the order they were pressed.
    keys: Vec<u16>,
    buttons: u8,
    at: Point,
}

impl<P: Post> Fingers<P> {
    pub fn new(post: P) -> Fingers<P> {
        Fingers { post, keys: Vec::new(), buttons: 0, at: Point { x: 0.0, y: 0.0 } }
    }

    pub fn holds_key(&self, code: u16) -> bool {
        self.keys.contains(&code)
    }

    /// The buttons that are down, as in `macremote_proto::buttons`.
    pub fn buttons(&self) -> u8 {
        self.buttons
    }

    /// Where the pointer is now.
    pub fn pointer_now(&self) -> Point {
        self.post.pointer()
    }

    /// Where the last pointer event went.
    pub fn at(&self) -> Point {
        self.at
    }

    pub fn key(&mut self, code: u16, down: bool, flags: u32) {
        note_key(&mut self.keys, code, down);
        self.post.post(&Act::Key { code, down, flags });
    }

    /// Moves the pointer, and presses and releases what differs in `buttons`.
    pub fn pointer(&mut self, at: Point, buttons: u8, clicks: u8) {
        let by = ((at.x - self.at.x) as i64, (at.y - self.at.y) as i64);
        let changed = buttons ^ self.buttons;
        if changed == 0 {
            let held = BUTTONS.iter().find(|(bit, _)| buttons & bit != 0).map(|(_, button)| *button);
            self.post.post(&Act::Move { at, by, held });
        }
        for (bit, button) in BUTTONS {
            if changed & bit != 0 {
                let down = buttons & bit != 0;
                self.post.post(&Act::Button { button, down, at, by, clicks: clicks.max(1) });
            }
        }
        self.buttons = buttons;
        self.at = at;
    }

    /// Scrolls whatever is under the pointer.
    pub fn scroll(&mut self, dx: f32, dy: f32, precise: bool) {
        self.post.post(&Act::Scroll { at: None, dx, dy, precise });
    }

    /// Scrolls what is at `at`: the pointer goes there first, as something else
    /// may have moved it since.
    pub fn scroll_at(&mut self, at: Point, dx: f32, dy: f32, precise: bool) {
        let now = self.post.pointer();
        if (now.x - at.x).abs() >= 1.0 || (now.y - at.y).abs() >= 1.0 {
            self.pointer(at, self.buttons, 0);
        }
        self.post.post(&Act::Scroll { at: Some(at), dx, dy, precise });
    }

    /// The last key goes first: a modifier is pressed before what it modifies.
    pub fn release_keys(&mut self) {
        for code in std::mem::take(&mut self.keys).into_iter().rev() {
            self.post.post(&Act::Key { code, down: false, flags: 0 });
        }
    }
}

/// Keeps `held` in step with a key event. A key that repeats is down once.
fn note_key(held: &mut Vec<u16>, code: u16, down: bool) {
    held.retain(|other| *other != code);
    if down {
        held.push(code);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// Writes down what would have been posted.
    #[derive(Clone, Default)]
    pub struct Recorder {
        pub acts: Rc<RefCell<Vec<Act>>>,
        /// Where the pointer is, if something else has moved it.
        pub elsewhere: Rc<Cell<Option<Point>>>,
    }

    impl Recorder {
        pub fn take(&self) -> Vec<Act> {
            std::mem::take(&mut self.acts.borrow_mut())
        }
    }

    impl Post for Recorder {
        fn post(&mut self, act: &Act) {
            if let Act::Move { at, .. } | Act::Button { at, .. } = act {
                self.elsewhere.set(Some(*at));
            }
            self.acts.borrow_mut().push(*act);
        }
        fn pointer(&self) -> Point {
            self.elsewhere.get().unwrap_or(Point { x: 0.0, y: 0.0 })
        }
    }

    pub fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn the_keys_held_are_those_pressed_and_not_released() {
        let mut held = Vec::new();
        // Command, then C, which repeats; Shift comes and goes.
        for (code, down) in [(55, true), (8, true), (8, true), (56, true), (56, false)] {
            note_key(&mut held, code, down);
        }
        assert_eq!(held, [55, 8]);
        note_key(&mut held, 3, false);
        note_key(&mut held, 55, false);
        assert_eq!(held, [8]);
    }

    #[test]
    fn moves_are_drags_while_a_button_is_held() {
        let recorder = Recorder::default();
        let mut fingers = Fingers::new(recorder.clone());
        fingers.pointer(point(10.0, 20.0), 0, 0);
        fingers.pointer(point(10.0, 20.0), buttons::LEFT, 0);
        fingers.pointer(point(13.5, 18.0), buttons::LEFT, 0);
        fingers.pointer(point(13.5, 18.0), buttons::RIGHT, 2);
        let (at, then) = (point(10.0, 20.0), point(13.5, 18.0));
        let button = |button, down, at, by, clicks| Act::Button { button, down, at, by, clicks };
        assert_eq!(
            recorder.take(),
            [
                Act::Move { at, by: (10, 20), held: None },
                button(Button::Left, true, at, (0, 0), 1),
                Act::Move { at: then, by: (3, -2), held: Some(Button::Left) },
                button(Button::Left, false, then, (0, 0), 2),
                button(Button::Right, true, then, (0, 0), 2),
            ]
        );
        assert_eq!(fingers.buttons(), buttons::RIGHT);
    }

    #[test]
    fn scrolling_at_a_place_takes_the_pointer_there_if_it_is_not() {
        let recorder = Recorder::default();
        let mut fingers = Fingers::new(recorder.clone());
        let at = point(50.0, 60.0);
        let scroll = Act::Scroll { at: Some(at), dx: 0.0, dy: 3.0, precise: true };
        fingers.scroll_at(at, 0.0, 3.0, true);
        fingers.scroll_at(at, 0.0, 3.0, true);
        assert_eq!(recorder.take(), [Act::Move { at, by: (50, 60), held: None }, scroll, scroll]);
        recorder.elsewhere.set(Some(point(900.0, 60.0))); // the host's own mouse
        fingers.scroll_at(at, 0.0, 3.0, true);
        assert_eq!(recorder.take(), [Act::Move { at, by: (0, 0), held: None }, scroll]);
    }

    #[test]
    fn only_what_lets_go_lets_go() {
        let at = point(1.0, 1.0);
        let button = |down| Act::Button { button: Button::Left, down, at, by: (0, 0), clicks: 1 };
        assert!(Act::Key { code: 1, down: false, flags: 0 }.lets_go() && button(false).lets_go());
        assert!(!Act::Key { code: 1, down: true, flags: 0 }.lets_go() && !button(true).lets_go());
        assert!(!Act::Move { at, by: (0, 0), held: None }.lets_go());
        assert!(!Act::Scroll { at: None, dx: 0.0, dy: 1.0, precise: false }.lets_go());
    }
}
