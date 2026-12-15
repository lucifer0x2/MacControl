//! Which of the local windows has the keyboard, and with it which view may send
//! input. The windows are in programs of their own, so what they say of it can
//! cross on the way.

/// The windows that said they have the focus and did not say they lost it,
/// the latest last. Only that one has it.
#[derive(Debug, Default)]
pub struct Focus {
    claims: Vec<u16>,
}

impl Focus {
    /// The latest to gain it wins.
    pub fn gained(&mut self, view: u16) {
        self.lost(view);
        self.claims.push(view);
    }

    /// From any but the holder this changes nothing: somebody gained the focus
    /// since, and said so first. If it is the holder's and an earlier one never
    /// lost it, that one has it: its gain was overtaken by this one's.
    pub fn lost(&mut self, view: u16) {
        self.claims.retain(|claim| *claim != view);
    }

    pub fn holder(&self) -> Option<u16> {
        self.claims.last().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: u16 = 0;
    const WINDOW: u16 = 1;

    #[test]
    fn the_latest_to_gain_the_focus_has_it() {
        let mut focus = Focus::default();
        assert_eq!(focus.holder(), None);
        focus.gained(DESKTOP);
        assert_eq!(focus.holder(), Some(DESKTOP));
        focus.lost(DESKTOP);
        assert_eq!(focus.holder(), None, "neither has it on the way from one to the other");
        focus.gained(WINDOW);
        assert_eq!(focus.holder(), Some(WINDOW));
    }

    #[test]
    fn a_loss_that_comes_late_changes_nothing() {
        let mut focus = Focus::default();
        focus.gained(DESKTOP);
        focus.gained(WINDOW);
        focus.lost(DESKTOP);
        assert_eq!(focus.holder(), Some(WINDOW));
        focus.lost(DESKTOP);
        assert_eq!(focus.holder(), Some(WINDOW));
        focus.lost(WINDOW);
        assert_eq!(focus.holder(), None);
    }

    #[test]
    fn a_gain_that_comes_late_holds_only_until_its_loss_comes_too() {
        // The window had the focus for a moment before Desktop got it.
        let mut focus = Focus::default();
        focus.gained(DESKTOP);
        focus.gained(WINDOW);
        focus.lost(WINDOW);
        assert_eq!(focus.holder(), Some(DESKTOP));
    }

    #[test]
    fn gaining_it_twice_counts_once() {
        let mut focus = Focus::default();
        focus.gained(DESKTOP);
        focus.gained(WINDOW);
        focus.gained(DESKTOP);
        focus.gained(DESKTOP);
        focus.lost(DESKTOP);
        assert_eq!(focus.holder(), Some(WINDOW));
    }
}
