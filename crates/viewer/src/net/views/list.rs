//! The host's windows that can be opened, as last heard.

use macremote_proto::WindowInfo;
use std::time::{Duration, Instant};

/// The host only looks at what is there, so this long means something is wrong.
const OVERDUE_AFTER: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Listing {
    /// Not asked for since the list was last cleared.
    #[default]
    Unknown,
    /// The host's screen is locked, and it lists nothing.
    Locked,
    /// There may be none.
    Windows(Vec<WindowInfo>),
    NoAnswer,
}

/// What the picker shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowList {
    pub listing: Listing,
    /// An answer is on its way, which replaces the listing.
    pub loading: bool,
}

#[derive(Default)]
pub(super) struct List {
    /// The number of the latest request.
    request: u32,
    asked: Option<Instant>,
    listing: Listing,
}

impl List {
    /// The number to ask with. Answers to earlier ones no longer count.
    pub fn ask(&mut self, now: Instant) -> u32 {
        self.request = self.request.wrapping_add(1);
        self.asked = Some(now);
        self.request
    }

    /// Returns whether this was the answer to the latest request.
    pub fn answered(&mut self, request: u32, locked: bool, windows: Vec<WindowInfo>) -> bool {
        let wanted = self.asked.is_some() && request == self.request;
        if wanted {
            self.settle(if locked { Listing::Locked } else { Listing::Windows(windows) });
        }
        wanted
    }

    /// What is known is old, and no answer still on its way counts.
    pub fn clear(&mut self, locked: bool) {
        self.settle(if locked { Listing::Locked } else { Listing::Unknown });
    }

    /// The host's screen is not locked any more. Returns whether the list
    /// said so.
    pub fn unlocked(&mut self) -> bool {
        let was_locked = self.listing == Listing::Locked;
        if was_locked {
            self.listing = Listing::Unknown;
        }
        was_locked
    }

    /// Gives up on an answer that does not come. Returns whether it just did.
    pub fn tick(&mut self, now: Instant) -> bool {
        let overdue = self.asked.is_some_and(|asked| now.saturating_duration_since(asked) >= OVERDUE_AFTER);
        if overdue {
            self.settle(Listing::NoAnswer);
        }
        overdue
    }

    pub fn shown(&self) -> WindowList {
        WindowList { listing: self.listing.clone(), loading: self.asked.is_some() }
    }

    fn settle(&mut self, listing: Listing) {
        (self.listing, self.asked) = (listing, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::{Name, Size, WindowHandle};

    fn window(handle: u64) -> WindowInfo {
        let points = Size::new(800, 600).unwrap();
        WindowInfo { handle: WindowHandle(handle), app: Name::new("App"), title: Name::new("Title"), points }
    }

    fn windows(handles: &[u64]) -> Listing {
        Listing::Windows(handles.iter().copied().map(window).collect())
    }

    #[test]
    fn only_the_answer_to_the_latest_request_counts() {
        let (mut list, now) = (List::default(), Instant::now());
        assert_eq!(list.shown(), WindowList::default());
        assert!(!list.answered(0, false, vec![window(9)]), "nobody asked");
        let first = list.ask(now);
        let second = list.ask(now);
        assert!(!list.answered(first, false, vec![window(1)]));
        assert_eq!(list.shown(), WindowList { listing: Listing::Unknown, loading: true });
        assert!(list.answered(second, false, vec![window(2)]));
        assert!(!list.answered(second, false, vec![window(3)]), "answered already");
        assert_eq!(list.shown(), WindowList { listing: windows(&[2]), loading: false });
        list.ask(now);
        assert_eq!(
            list.shown(),
            WindowList { listing: windows(&[2]), loading: true },
            "shown until the next one is there"
        );
    }

    #[test]
    fn no_windows_and_a_locked_screen_are_told_apart() {
        let (mut list, now) = (List::default(), Instant::now());
        let request = list.ask(now);
        list.answered(request, false, vec![]);
        assert_eq!(list.shown().listing, windows(&[]));
        let request = list.ask(now);
        list.answered(request, true, vec![]);
        assert_eq!(list.shown().listing, Listing::Locked);
        assert!(list.unlocked() && !list.unlocked());
        assert_eq!(list.shown().listing, Listing::Unknown, "to be asked for again");
    }

    #[test]
    fn an_answer_from_before_the_list_was_cleared_does_not_bring_it_back() {
        let (mut list, now) = (List::default(), Instant::now());
        for locked in [true, false] {
            let request = list.ask(now);
            list.clear(locked);
            assert!(!list.answered(request, false, vec![window(1)]));
            let listing = if locked { Listing::Locked } else { Listing::Unknown };
            assert_eq!(list.shown(), WindowList { listing, loading: false });
        }
    }

    #[test]
    fn an_answer_that_does_not_come_is_given_up_once() {
        let (mut list, start) = (List::default(), Instant::now());
        assert!(!list.tick(start + OVERDUE_AFTER));
        let request = list.ask(start);
        assert!(!list.tick(start + OVERDUE_AFTER / 2));
        assert!(list.tick(start + OVERDUE_AFTER));
        assert!(!list.tick(start + OVERDUE_AFTER * 2));
        assert_eq!(list.shown(), WindowList { listing: Listing::NoAnswer, loading: false });
        assert!(!list.answered(request, false, vec![]), "too late");
    }
}
