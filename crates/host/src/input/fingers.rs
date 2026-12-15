//! What is pressed on this Mac on behalf of one view, and what has to be posted
//! for the next change of it. Where an event goes is decided before it gets here.

use crate::window::Point;
use macremote_proto::{buttons, ScrollPhase};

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
    /// What a gesture began with the app keeps for the rest of it.
    Scroll {
        at: Option<Point>,
        dx: f32,
        dy: f32,
        precise: bool,
        phase: ScrollPhase,
    },
}

impl Act {
    /// Whether it only lets go of something.
    pub fn lets_go(&self) -> bool {
        match self {
            Act::Key { down, .. } | Act::Button { down, .. } => !down,
            Act::Scroll { phase, .. } => phase.ends(),
            Act::Move { .. } => false,
        }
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
    /// Where a gesture of scrolling that has not ended went last.
    scrolling: Option<Point>,
}

impl<P: Post> Fingers<P> {
    pub fn new(post: P) -> Fingers<P> {
        Fingers { post, keys: Vec::new(), buttons: 0, at: Point { x: 0.0, y: 0.0 }, scrolling: None }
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
        self.post.post(&Act::Scroll { at: None, dx, dy, precise, phase: ScrollPhase::None });
    }

    /// Whether a gesture of scrolling has begun and not ended.
    #[cfg(test)]
    pub fn is_scrolling(&self) -> bool {
        self.scrolling.is_some()
    }

    /// Scrolls what is at `at`: the pointer goes there first, as something else
    /// may have moved it since. A gesture whose beginning was not carried out
    /// begins here. One that ends does so with `end_scroll`.
    pub fn scroll_at(&mut self, at: Point, dx: f32, dy: f32, precise: bool, phase: ScrollPhase) {
        if phase.ends() {
            return self.end_scroll(phase);
        }
        let now = self.post.pointer();
        if (now.x - at.x).abs() >= 1.0 || (now.y - at.y).abs() >= 1.0 {
            self.pointer(at, self.buttons, 0);
        }
        let phase = match phase {
            ScrollPhase::Changed if self.scrolling.is_none() => ScrollPhase::Began,
            phase => phase,
        };
        if phase != ScrollPhase::None {
            self.scrolling = Some(at);
        }
        self.post.post(&Act::Scroll { at: Some(at), dx, dy, precise, phase });
    }

    /// Ends the gesture where it went last, as a release: it was meant for what
    /// it began with. Nothing if there is none.
    pub fn end_scroll(&mut self, phase: ScrollPhase) {
        if let Some(at) = self.scrolling.take() {
            self.post.post(&Act::Scroll { at: Some(at), dx: 0.0, dy: 0.0, precise: true, phase });
        }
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
pub mod tests;
