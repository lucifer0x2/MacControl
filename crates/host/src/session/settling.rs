//! When a window has a new size: not while somebody drags its corner, but once
//! it has stayed the same for a moment. Pure logic.
//!
//! While a window is minimised or zooms open, the window server reports the
//! sizes of that animation, down to the one of its tile in the Dock. The app
//! does not draw its window in them, and no picture shows it so.

use crate::stage::Points;

const SETTLED_AFTER_MS: u64 = 150;
/// The same for a size that no picture has shown. Longer than a size in an
/// animation lasts on a busy Mac.
const SETTLED_UNSEEN_AFTER_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Settled {
    /// The window has this size now. With the request that asked for it, if
    /// one did.
    Size(Points, Option<u32>),
    /// This request has been carried out, and the window has the size it had.
    Answer(u32),
}

pub struct Settling {
    size: Points,
    /// Another size that was seen, and since when it has been the same.
    other: Option<(Points, u64)>,
    /// The newest request, and when the window was asked.
    asked: Option<(u32, u64)>,
}

impl Settling {
    pub fn new(size: Points) -> Settling {
        Settling { size, other: None, asked: None }
    }

    /// The window has been asked for another size, and may take it only now.
    pub fn asked(&mut self, now_ms: u64, request: u32) {
        self.asked = Some((request, now_ms));
    }

    /// The window has had another size than the last one taken.
    pub fn is_changing(&self) -> bool {
        self.other.is_some()
    }

    /// The window is not on screen. It may come back in the size that it was last
    /// seen in on its way there, and that starts anew then.
    pub fn out_of_sight(&mut self) {
        self.other = None;
    }

    /// Takes a look at the window; call it every few milliseconds. `pictured` is
    /// whether a picture has shown the window in this very size.
    pub fn look(&mut self, now_ms: u64, seen: Points, pictured: bool) -> Option<Settled> {
        let over = |since: u64| now_ms - since >= SETTLED_AFTER_MS;
        if seen.is_about(self.size) {
            self.other = None;
            return self.asked.take_if(|(_, since)| over(*since)).map(|(request, _)| Settled::Answer(request));
        }
        match self.other {
            Some((size, since)) if size.is_about(seen) => {
                let asked = self.asked.is_none_or(|(_, asked)| over(asked));
                let long_enough = over(since) && (pictured || now_ms - since >= SETTLED_UNSEEN_AFTER_MS);
                if !long_enough || !asked {
                    return None;
                }
                (self.size, self.other) = (seen, None);
                Some(Settled::Size(seen, self.asked.take().map(|(request, _)| request)))
            }
            _ => {
                self.other = Some((seen, now_ms));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: f64) -> Points {
        Points { width, height: 600.0 }
    }

    #[test]
    fn a_size_counts_once_it_has_stayed_the_same() {
        let mut settling = Settling::new(size(800.0));
        assert_eq!(settling.look(0, size(800.0), true), None);
        for step in 1..20 {
            assert_eq!(settling.look(step * 50, size(800.0 + step as f64 * 10.0), true), None, "it still grows");
        }
        assert_eq!(settling.look(1_000, size(990.0), true), None);
        assert_eq!(settling.look(1_050, size(990.4), true), None, "rounding is no change");
        assert_eq!(settling.look(1_100, size(990.0), true), Some(Settled::Size(size(990.0), None)));
        assert_eq!(settling.look(1_500, size(990.0), true), None, "said once");
    }

    #[test]
    fn a_size_that_goes_back_again_was_nothing() {
        let mut settling = Settling::new(size(800.0));
        settling.look(0, size(900.0), true);
        settling.look(100, size(800.0), true);
        settling.look(140, size(900.0), true);
        assert_eq!(settling.look(200, size(900.0), true), None, "counted from the second time");
        assert_eq!(settling.look(290, size(900.0), true), Some(Settled::Size(size(900.0), None)));
    }

    #[test]
    fn a_request_is_answered_with_the_size_that_came_of_it() {
        let mut settling = Settling::new(size(800.0));
        settling.asked(1_000, 7);
        assert_eq!(settling.look(1_010, size(850.0), true), None);
        assert_eq!(settling.look(1_160, size(850.0), true), Some(Settled::Size(size(850.0), Some(7))));
        assert_eq!(settling.look(1_400, size(850.0), true), None);
    }

    #[test]
    fn a_request_that_changed_nothing_is_answered_as_well() {
        let mut settling = Settling::new(size(800.0));
        settling.asked(1_000, 7);
        assert_eq!(settling.look(1_100, size(800.0), true), None, "the app may be slow");
        settling.asked(1_120, 8);
        assert_eq!(settling.look(1_200, size(800.0), true), None);
        assert_eq!(settling.look(1_270, size(800.0), true), Some(Settled::Answer(8)), "the newest one");
        assert_eq!(settling.look(2_000, size(800.0), true), None);
    }

    #[test]
    fn the_time_out_of_sight_does_not_count() {
        let mut settling = Settling::new(size(800.0));
        assert_eq!(settling.look(0, size(56.0), false), None);
        settling.out_of_sight();
        assert_eq!(settling.look(60_000, size(56.0), false), None);
        assert_eq!(settling.look(60_900, size(56.0), false), None);
        assert_eq!(settling.look(60_950, size(800.0), false), None);
    }

    #[test]
    fn a_size_that_no_picture_shows_has_to_last_much_longer() {
        let mut settling = Settling::new(size(800.0));
        for step in 0..20 {
            assert_eq!(settling.look(step * 50, size(56.0), false), None, "{step}");
        }
        assert_eq!(settling.look(1_000, size(56.0), false), Some(Settled::Size(size(56.0), None)));
        let mut settling = Settling::new(size(800.0));
        settling.look(0, size(700.0), false);
        assert_eq!(settling.look(200, size(700.0), false), None);
        assert_eq!(settling.look(250, size(700.0), true), Some(Settled::Size(size(700.0), None)), "now there is one");
    }
}
