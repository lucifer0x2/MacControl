//! Which frames may be shown, and whether what is on screen is the window as
//! the host last described it. Frames and descriptions come on different ways,
//! so either can be ahead of the other.

use crate::helper::{Cover, Label};
use macremote_proto::{Control, ViewKey, ViewOnly, WindowState};

#[derive(Default)]
pub(super) struct Gate {
    /// Nothing from before this view counts any more.
    awaited: Option<ViewKey>,
    cover: Option<Cover>,
    state: Option<(ViewKey, WindowState)>,
    shown: Option<Label>,
    picture: bool,
}

/// What the main thread has to know of it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Situation {
    pub cover: Option<Cover>,
    /// There is a picture, so nothing has to stand in for it.
    pub picture: bool,
    pub state: Option<(ViewKey, WindowState)>,
    /// The picture has the size and place that `state` speaks of. Without that
    /// a position in it means nothing to the host.
    pub in_step: bool,
}

impl Situation {
    /// Whether keys can go to the window, and what it makes of them.
    pub fn control(&self) -> Option<Control> {
        let (_, state) = self.state.filter(|_| self.picture && self.cover.is_none())?;
        Some(state.control)
    }

    pub fn takes_pointer(&self) -> bool {
        self.in_step && self.control().is_some_and(Control::takes_pointer)
    }

    /// Whether the host resizes its window when asked. It does so behind another
    /// window and for a slow app too, but not while a menu is open.
    pub fn can_be_resized(&self) -> bool {
        matches!(self.control(), Some(Control::Allowed | Control::ViewOnly(ViewOnly::Behind | ViewOnly::Busy)))
    }
}

impl Gate {
    pub fn await_picture(&mut self, key: ViewKey) {
        // What the host says of a view may overtake this.
        let state = self.state.filter(|(of, _)| *of == key);
        *self = Gate { awaited: Some(key), state, ..Gate::default() };
    }

    pub fn cover(&mut self, why: Cover) {
        *self = Gate { awaited: self.awaited, cover: Some(why), ..Gate::default() };
    }

    pub fn set_state(&mut self, key: ViewKey, state: WindowState) {
        if self.is_current(key) {
            self.state = Some((key, state));
        }
    }

    /// Whether to show this frame. One that does not say which it is gets the
    /// benefit of the doubt.
    pub fn lets_in(&self, label: Option<Label>) -> bool {
        self.cover.is_none() && label.is_none_or(|(key, _)| self.is_current(key))
    }

    pub fn shown(&mut self, label: Option<Label>) {
        (self.picture, self.shown) = (true, label);
    }

    /// The picture was taken away, but another may follow.
    pub fn cleared(&mut self) {
        (self.picture, self.shown) = (false, None);
    }

    pub fn situation(&self) -> Situation {
        let in_step = match (self.state, self.shown) {
            (Some((of, state)), Some((key, number))) => self.picture && of == key && number >= state.first_frame,
            _ => false,
        };
        Situation { cover: self.cover, picture: self.picture, state: self.state, in_step }
    }

    /// Of the awaited generation or a later one.
    fn is_current(&self, key: ViewKey) -> bool {
        self.awaited.is_none_or(|awaited| key.view == awaited.view && key.generation >= awaited.generation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::{Size, StopReason};

    const FIRST: ViewKey = ViewKey { view: 1, generation: 1 };
    const SECOND: ViewKey = ViewKey { view: 1, generation: 2 };
    const LOCKED: Cover = Cover::Stopped(StopReason::Locked);

    fn state(geometry: u32, first_frame: u32, control: Control) -> WindowState {
        let points = Size::new(800, 600).unwrap();
        WindowState { geometry, points, pixels: points, first_frame, control, resize: None }
    }

    fn awaiting(key: ViewKey) -> Gate {
        let mut gate = Gate::default();
        gate.await_picture(key);
        gate
    }

    #[test]
    fn the_pointer_waits_for_a_picture_of_the_reported_size() {
        let mut gate = awaiting(FIRST);
        gate.set_state(FIRST, state(1, 0, Control::Allowed));
        assert!(gate.situation().control().is_none(), "there is nothing to see yet");
        gate.shown(Some((FIRST, 0)));
        assert!(gate.situation().takes_pointer());
        gate.set_state(FIRST, state(2, 9, Control::Allowed));
        gate.shown(Some((FIRST, 8)));
        let resizing = gate.situation();
        assert!(!resizing.takes_pointer() && resizing.control() == Some(Control::Allowed), "keys have no place");
        gate.shown(Some((FIRST, 9)));
        assert!(gate.situation().takes_pointer());
    }

    #[test]
    fn a_picture_that_is_ahead_of_its_description_is_in_step_once_that_comes() {
        let mut gate = awaiting(FIRST);
        gate.shown(Some((FIRST, 3)));
        assert!(!gate.situation().in_step);
        gate.set_state(FIRST, state(1, 2, Control::Allowed));
        assert!(gate.situation().in_step);
    }

    #[test]
    fn nothing_of_an_older_generation_gets_through() {
        let mut gate = awaiting(FIRST);
        gate.set_state(FIRST, state(1, 0, Control::Allowed));
        gate.shown(Some((FIRST, 50)));
        gate.await_picture(SECOND);
        assert!(!gate.lets_in(Some((FIRST, 51))) && gate.lets_in(Some((SECOND, 0))));
        assert!(!gate.lets_in(Some((ViewKey { view: 2, generation: 2 }, 0))), "another window's");
        gate.set_state(FIRST, state(1, 0, Control::Allowed));
        assert_eq!(gate.situation(), Situation::default());
        gate.set_state(SECOND, state(1, 0, Control::Allowed));
        assert!(!gate.situation().in_step, "the fiftieth frame was of the last one");
        gate.shown(Some((SECOND, 0)));
        assert!(gate.situation().takes_pointer());
    }

    #[test]
    fn a_description_may_come_before_the_word_that_its_view_begins() {
        let mut gate = awaiting(FIRST);
        gate.set_state(SECOND, state(1, 0, Control::Allowed));
        gate.await_picture(SECOND);
        gate.shown(Some((SECOND, 0)));
        assert!(gate.situation().takes_pointer());
    }

    #[test]
    fn behind_a_cover_there_is_no_picture_until_one_is_awaited() {
        let mut gate = awaiting(FIRST);
        gate.set_state(FIRST, state(1, 0, Control::Allowed));
        gate.shown(Some((FIRST, 0)));
        gate.cover(LOCKED);
        let covered = gate.situation();
        assert!(covered.cover == Some(LOCKED) && !covered.picture && covered.control().is_none());
        assert!(!gate.lets_in(Some((FIRST, 1))) && !gate.lets_in(Some((SECOND, 0))) && !gate.lets_in(None));
        gate.await_picture(SECOND);
        assert!(gate.situation().cover.is_none() && gate.lets_in(Some((SECOND, 0))));
        assert!(!gate.lets_in(Some((FIRST, 2))), "late, and from before the lock");
    }

    #[test]
    fn a_cleared_picture_takes_no_input() {
        let mut gate = awaiting(FIRST);
        gate.set_state(FIRST, state(1, 0, Control::Allowed));
        gate.shown(Some((FIRST, 0)));
        gate.cleared();
        assert!(gate.situation().control().is_none() && !gate.situation().takes_pointer());
        assert!(gate.lets_in(Some((FIRST, 1))));
    }

    #[test]
    fn what_the_host_allows_is_what_goes() {
        let mut gate = awaiting(FIRST);
        gate.shown(Some((FIRST, 0)));
        gate.set_state(FIRST, state(1, 0, Control::Allowed));
        assert!(gate.situation().takes_pointer() && gate.situation().can_be_resized());
        let cases = [
            (ViewOnly::Behind, true, true),
            (ViewOnly::Busy, true, true),
            (ViewOnly::Menu, true, false),
            (ViewOnly::Dialog, false, false),
            (ViewOnly::NoPermission, false, false),
            (ViewOnly::NotIdentified, false, false),
            (ViewOnly::NotOnScreen, false, false),
        ];
        for (why, pointer, resize) in cases {
            gate.set_state(FIRST, state(1, 0, Control::ViewOnly(why)));
            let situation = gate.situation();
            assert_eq!(situation.control(), Some(Control::ViewOnly(why)));
            assert_eq!((situation.takes_pointer(), situation.can_be_resized()), (pointer, resize), "{why:?}");
        }
        gate.cover(LOCKED);
        assert!(!gate.situation().can_be_resized());
    }
}
