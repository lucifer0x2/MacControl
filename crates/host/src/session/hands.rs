//! Who carries out the input for one window, and what the two sides of that
//! tell each other. The session decides which view has the focus and drops what
//! is out of date; the hands decide whether an event would reach the window.

pub use crate::window::Wanted;
use macremote_proto::{Control, MenuItem, MenuOutcome, Size, WindowInput};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Made and used on one thread, the one that all input of the session goes
/// through, so nothing of another view is done while one of these runs.
///
/// Only the view with the focus is asked to `act`, between `focus_gained` and
/// `let_go`. The rest may come at any time.
pub trait WindowHands {
    /// What is asked of these hands from now on counts only while it is wanted:
    /// not any more once the focus goes to another view or the session pauses.
    /// They have to give up soon then, as somebody waits for `let_go`.
    fn while_wanted(&mut self, _wanted: Wanted) {}
    /// When the next event got here, and how long it may still wait for an app
    /// that is slow to answer. A text must not arrive with holes in it, so for
    /// keys it matters what came how soon after what.
    fn happened(&mut self, _at: Instant, _until: Instant) {}
    /// Checks and carries out one event, or drops it.
    fn act(&mut self, input: WindowInput);
    /// An event that has waited too long to be carried out. What it releases is
    /// released all the same.
    fn too_late(&mut self, input: WindowInput) {
        self.act(input);
    }
    /// Lets go of every key and button that is still held, without checks. Also
    /// the last thing that is asked before these hands go.
    fn let_go(&mut self);
    /// The view has the focus from now on: the window may come to the front.
    fn focus_gained(&mut self);
    /// `Message::ResizeWindow`. Answered with `Report::Resized`, always.
    fn resize(&mut self, request: u32, points: Size);
    /// `Message::ListMenus`. Answered with `Report::Menus`, always.
    fn menus(&mut self, request: u32);
    /// `Message::PressMenu`. Answered with `Report::MenuPressed`, always.
    fn press_menu(&mut self, request: u32, path: &[u16], title: &str);
    /// Called a few times a second, to find out whether the window takes input
    /// now. `Report::Control` says so.
    fn look(&mut self) {}
    /// The same without the focus. Nobody waits for the answer, but the view with
    /// the focus waits for these hands: they may take their time only when it is
    /// `quiet` there.
    fn look_behind(&mut self, _quiet: bool) {
        self.look();
    }
}

/// How long a key or a click may wait for an app that is slow to answer.
pub const KEYS_WAIT: Duration = Duration::from_secs(2);

/// What the hands have to say to the session, which tells the viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// Said once as soon as it is known, and again whenever it changes. The
    /// session itself sees to windows that are not on screen.
    Control(Control),
    /// The window was asked for another size, or could not be. The session
    /// looks up which one it has then.
    Resized {
        request: u32,
    },
    /// The app has closed the window, although the window server still knows it.
    Closed,
    Menus {
        request: u32,
        menus: Vec<MenuItem>,
    },
    MenuPressed {
        request: u32,
        outcome: MenuOutcome,
    },
}

/// How the hands say it. Does not block.
pub type Reports = Box<dyn Fn(Report) + Send>;

/// The size of the window that the viewer's newest picture shows, or is about
/// to show. Pointer events carry the `number` they were aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    pub number: u32,
    /// Rounded from what the window server says.
    pub points: Size,
}

/// The newest `Geometry` of a view and a few from before: set by the session.
#[derive(Debug, Default)]
pub struct CurrentGeometry(Mutex<VecDeque<Geometry>>);

/// More than change on the way to the viewer and back while a window is being
/// resized.
const REMEMBERED: usize = 8;

impl CurrentGeometry {
    /// `None` until the window's size is known.
    pub fn get(&self) -> Option<Geometry> {
        self.0.lock().unwrap().back().copied()
    }

    /// The size the window had in this geometry, if it was one of the last few.
    pub fn size_of(&self, number: u32) -> Option<Size> {
        self.0.lock().unwrap().iter().rev().find(|geometry| geometry.number == number).map(|geometry| geometry.points)
    }

    pub fn set(&self, geometry: Geometry) {
        let mut known = self.0.lock().unwrap();
        if known.len() == REMEMBERED {
            known.pop_front();
        }
        known.push_back(geometry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_geometry_reads_back_and_is_none_at_first() {
        let current = CurrentGeometry::default();
        assert_eq!(current.get(), None);
        for (number, width, height) in [(0, 1, 1), (7, 1200, 803), (u32::MAX, 16_384, 16_384)] {
            let geometry = Geometry { number, points: Size::new(width, height).unwrap() };
            current.set(geometry);
            assert_eq!(current.get(), Some(geometry));
        }
    }

    #[test]
    fn the_last_few_geometries_are_remembered() {
        let current = CurrentGeometry::default();
        let size = |side| Size::new(side, 300).unwrap();
        for number in 0..=20 {
            current.set(Geometry { number, points: size(100 + number) });
        }
        assert_eq!((current.size_of(20), current.size_of(13)), (Some(size(120)), Some(size(113))));
        assert_eq!((current.size_of(12), current.size_of(21)), (None, None), "long ago, and never said");
    }
}
