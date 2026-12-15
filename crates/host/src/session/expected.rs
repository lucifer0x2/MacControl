//! Which pictures of a window are wanted: those that show it in the size the
//! viewer is told about. While a window changes its size the capture goes on
//! delivering pictures that show the new one squeezed into the old one, and
//! after that some that were on their way.

use crate::log;
use crate::stage::{Content, Points, Shot};
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use std::sync::Mutex;

/// Without a wanted picture for this long something is wrong: there is always
/// one after a capture has begun or was set to another size.
const TOO_LONG_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    /// The window's size.
    pub points: Points,
    /// That of the pictures the capture is set to.
    pub pixels: (u32, u32),
}

#[derive(Default)]
struct State {
    wanted: Option<Wanted>,
    /// Since when a wanted picture is waited for.
    none_since_ms: Option<u64>,
    /// The first unwanted one in a row is in the log.
    said: bool,
    /// What is said about the newest picture, wanted or not.
    newest: Option<Content>,
    /// Pixels per point of the display, as of the first picture and the last.
    density: Option<(f64, f64)>,
}

/// Shared by the session's loop and the capture.
#[derive(Default)]
pub struct Expected(Mutex<State>);

impl Expected {
    /// Runs `act` if the picture is wanted, and returns whether it was. No other
    /// size can become the wanted one in the meantime.
    pub fn pass(&self, now_ms: u64, shot: &Shot, act: impl FnOnce()) -> bool {
        let mut state = self.0.lock().unwrap();
        let Some(wanted) = state.wanted else { return false };
        state.newest = shot.content.or(state.newest);
        if let Some(density) = shot.content.map(|content| content.pixels_per_point).filter(|it| it.is_finite()) {
            state.density = Some((state.density.map_or(density, |(first, _)| first), density));
        }
        let pixels = (CVPixelBufferGetWidth(shot.image) as u32, CVPixelBufferGetHeight(shot.image) as u32);
        let shown = shot.content.is_none_or(|content| content.shows(wanted.points));
        let good = pixels == wanted.pixels && shown;
        if good {
            (state.none_since_ms, state.said) = (None, false);
            act();
        } else if !std::mem::replace(&mut state.said, true) {
            log::info(&format!("not shown: {pixels:?} pixels with {:?}, where {wanted:?} is expected", shot.content));
        }
        if !good {
            state.none_since_ms.get_or_insert(now_ms);
        }
        good
    }

    /// From now on these are wanted. `switch` runs while no picture passes.
    pub fn set(&self, now_ms: u64, wanted: Wanted, switch: impl FnOnce()) {
        let mut state = self.0.lock().unwrap();
        state.wanted = Some(wanted);
        state.none_since_ms = Some(now_ms);
        switch();
    }

    /// The wait for a picture counts from here: the capture is about to begin,
    /// or the window is changing its size.
    pub fn begun(&self, now_ms: u64) {
        self.0.lock().unwrap().none_since_ms = Some(now_ms);
    }

    /// Whether a wanted picture should have come long ago.
    pub fn at_a_loss(&self, now_ms: u64) -> bool {
        self.0.lock().unwrap().none_since_ms.is_some_and(|since| now_ms.saturating_sub(since) >= TOO_LONG_MS)
    }

    /// Whether the newest picture shows the window in this size, be it squeezed.
    pub fn has_shown(&self, points: Points) -> bool {
        self.0.lock().unwrap().newest.is_some_and(|content| content.shows(points))
    }

    /// Another capture is about to begin: the density counts from its start.
    pub fn start_over(&self) {
        self.0.lock().unwrap().density = None;
    }

    /// By how much the display's pixels per point have changed since the capture
    /// began, as when the window moves to another display. Says so once.
    pub fn density_change(&self) -> Option<f64> {
        let mut state = self.0.lock().unwrap();
        let (first, last) = state.density.filter(|(first, _)| *first > 0.0)?;
        let change = last / first;
        if (change - 1.0).abs() < 0.01 || change <= 0.0 {
            return None;
        }
        state.density = Some((last, last));
        Some(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::pictures;

    const SMALL: Points = Points { width: 32.0, height: 16.0 };
    const LARGE: Points = Points { width: 48.0, height: 24.0 };

    fn passes(expected: &Expected, now_ms: u64, pixels: (u32, u32), content: Option<Content>) -> bool {
        let image = pictures::plain(pixels.0, pixels.1);
        let mut ran = false;
        let passed = expected.pass(now_ms, &Shot { image: &image, content }, || ran = true);
        assert_eq!(passed, ran);
        passed
    }

    #[test]
    fn only_pictures_of_the_expected_size_pass() {
        let expected = Expected::default();
        let small = Some(Content::whole(SMALL, 2.0));
        assert!(!passes(&expected, 0, (64, 32), small), "nothing is expected yet");
        expected.set(0, Wanted { points: SMALL, pixels: (64, 32) }, || ());
        assert!(passes(&expected, 0, (64, 32), small));
        assert!(passes(&expected, 0, (64, 32), None), "nothing is said about it");
        assert!(!passes(&expected, 0, (128, 64), small), "one that was on its way");
        let squeezed = Content { scale: 2.0 / 3.0, ..Content::whole(SMALL, 2.0) };
        assert!(!passes(&expected, 0, (64, 32), Some(squeezed)), "the window is larger by now");
        expected.set(0, Wanted { points: LARGE, pixels: (64, 32) }, || ());
        assert!(passes(&expected, 0, (64, 32), Some(squeezed)), "in fewer pixels than it has");
    }

    #[test]
    fn what_is_wrong_for_long_is_noticed_and_never_passes() {
        let expected = Expected::default();
        expected.set(0, Wanted { points: SMALL, pixels: (64, 32) }, || ());
        let odd = Some(Content::whole(LARGE, 1.0));
        expected.begun(5_000);
        assert!(!passes(&expected, 5_900, (64, 32), odd));
        assert!(!expected.at_a_loss(5_999) && expected.at_a_loss(6_000));
        assert!(!passes(&expected, 60_000, (64, 32), odd), "however long it goes on");
        assert!(passes(&expected, 60_000, (64, 32), Some(Content::whole(SMALL, 2.0))));
        assert!(!expected.at_a_loss(90_000), "a still window is nothing wrong");
        expected.begun(90_000);
        assert!(!expected.at_a_loss(90_999), "another capture has a second as well");
    }

    #[test]
    fn another_density_is_noticed_once() {
        let expected = Expected::default();
        expected.set(0, Wanted { points: SMALL, pixels: (64, 32) }, || ());
        passes(&expected, 0, (64, 32), Some(Content::whole(SMALL, 2.0)));
        assert_eq!(expected.density_change(), None);
        passes(&expected, 0, (64, 32), Some(Content::whole(SMALL, 1.0)));
        assert_eq!(expected.density_change(), Some(0.5));
        assert_eq!(expected.density_change(), None);
        expected.start_over();
        passes(&expected, 0, (64, 32), Some(Content::whole(SMALL, 2.0)));
        assert_eq!(expected.density_change(), None, "as the new capture found it");
    }
}
