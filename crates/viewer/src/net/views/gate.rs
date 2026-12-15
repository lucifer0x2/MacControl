//! What of a window's input goes to the host: only that of the view with the
//! focus, and what was sent down always comes up again, whatever else changed
//! meanwhile.
//!
//! Whether the window takes it now is not asked here. The local window does, and
//! keeps back all that follows a key it has kept back (see `window::pause`); the
//! host does the same for what it gives up. This side may hear of a dialog before
//! the local window does, and a key dropped here would be known to neither: the
//! text would arrive with a hole in it.
//!
//! So what is dropped here is only what the local window cannot have sent as part
//! of a text. Until the host has described the window nothing goes, but the local
//! window has that from here, and does not send without it. One with the focus
//! begins anew when it gets it.

use macremote_proto::WindowEvent;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Gate {
    /// The host has said what the window is like since the view began.
    described: bool,
    keys: BTreeSet<u16>,
    /// Buttons the host was told are down.
    buttons: u8,
    /// Buttons that are down, also those the host was never told about.
    down: u8,
}

impl Gate {
    pub fn describe(&mut self) {
        self.described = true;
    }

    /// The host has let go of everything: the view lost the focus or stopped.
    pub fn let_go(&mut self) {
        self.keys.clear();
        self.buttons = 0;
    }

    /// The view stopped. A button that was down then is let go of on this side
    /// as well: the local window forgets it, and sends no release for it.
    pub fn reset(&mut self) {
        self.let_go();
        self.described = false;
        self.down = 0;
    }

    /// What to send for this event, if anything. `focused` is whether the view
    /// has the focus.
    pub fn pass(&mut self, event: WindowEvent, focused: bool) -> Option<WindowEvent> {
        let focused = focused && self.described;
        match event {
            WindowEvent::Key { code, down: false, .. } => (self.keys.remove(&code) && focused).then_some(event),
            WindowEvent::Key { code, .. } => {
                if focused {
                    self.keys.insert(code);
                }
                focused.then_some(event)
            }
            WindowEvent::Pointer { x, y, buttons, clicks } => {
                let pressed = buttons & !self.down;
                self.down = buttons;
                if !focused {
                    return None;
                }
                // A press the host did not get must not reach it as a drag.
                let told = buttons & (self.buttons | pressed);
                self.buttons = told;
                let (x, y) = (within(x), within(y));
                Some(WindowEvent::Pointer { x, y, buttons: told, clicks })
            }
            WindowEvent::Scroll { x, y, dx, dy, precise, phase } => {
                focused.then(|| WindowEvent::Scroll { x: within(x), y: within(y), dx, dy, precise, phase })
            }
        }
    }
}

/// A drag can leave the window. What is no number counts as its edge.
fn within(position: f32) -> f32 {
    if position.is_nan() {
        return 0.0;
    }
    position.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::{buttons, ScrollPhase};

    fn key(code: u16, down: bool) -> WindowEvent {
        WindowEvent::Key { code, down, flags: 0 }
    }

    fn pointer(buttons: u8) -> WindowEvent {
        WindowEvent::Pointer { x: 0.5, y: 0.5, buttons, clicks: 1 }
    }

    const SCROLL: WindowEvent =
        WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 1.0, precise: true, phase: ScrollPhase::Changed };

    fn described() -> Gate {
        let mut gate = Gate::default();
        gate.describe();
        gate
    }

    #[test]
    fn nothing_goes_before_the_host_has_described_the_window() {
        let mut gate = described();
        gate.pass(key(1, true), true);
        gate.reset();
        for event in [key(1, false), key(2, true), key(2, false), pointer(0), pointer(buttons::LEFT), SCROLL] {
            assert_eq!(gate.pass(event, true), None);
        }
        gate.describe();
        assert_eq!(gate.pass(key(1, true), true), Some(key(1, true)));
    }

    #[test]
    fn only_the_view_with_the_focus_sends() {
        let mut gate = described();
        for event in [key(1, true), pointer(0), SCROLL] {
            assert_eq!(gate.pass(event, false), None);
            assert_eq!(gate.pass(event, true), Some(event));
        }
    }

    /// Else a text could get a hole that neither the local window nor the host
    /// knows of.
    #[test]
    fn no_press_of_the_view_with_the_focus_is_ever_kept_back() {
        let (mut gate, mut seed) = (described(), 0x9e37_79b9_7f4a_7c15u64);
        for _ in 0..10_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let code = (seed % 40) as u16;
            match seed >> 60 {
                0 => gate.let_go(),
                1..=3 => drop(gate.pass(key(code, false), seed & 1 << 50 == 0)),
                4 | 5 => drop(gate.pass(pointer((seed >> 40) as u8 & 7), seed & 1 << 50 == 0)),
                6 => drop(gate.pass(key(code, true), false)),
                _ => assert_eq!(gate.pass(key(code, true), true), Some(key(code, true))),
            }
        }
    }

    #[test]
    fn what_went_down_comes_up_once_and_nothing_else_does() {
        let mut gate = described();
        gate.pass(key(1, true), true);
        assert_eq!(gate.pass(key(2, false), true), None, "it never went down");
        assert_eq!(gate.pass(key(1, false), true), Some(key(1, false)));
        assert_eq!(gate.pass(key(1, false), true), None, "once");
    }

    #[test]
    fn one_button_is_released_while_another_stays_down() {
        let mut gate = described();
        for held in [buttons::LEFT | buttons::RIGHT, buttons::RIGHT, 0] {
            assert_eq!(gate.pass(pointer(held), true), Some(pointer(held)));
        }
    }

    #[test]
    fn a_press_the_host_did_not_get_does_not_arrive_as_a_drag() {
        let mut gate = described();
        assert_eq!(gate.pass(pointer(buttons::LEFT), false), None);
        assert_eq!(gate.pass(pointer(buttons::LEFT), true), Some(pointer(0)), "the pointer moves, no more");
        gate.pass(pointer(0), true);
        assert_eq!(gate.pass(pointer(buttons::LEFT), true), Some(pointer(buttons::LEFT)));
    }

    #[test]
    fn what_was_held_is_forgotten_with_the_focus() {
        let mut gate = described();
        gate.pass(key(1, true), true);
        gate.pass(pointer(buttons::LEFT), true);
        gate.let_go();
        assert_eq!(gate.pass(key(1, false), true), None, "the host has let go of it already");
        assert_eq!(gate.pass(pointer(buttons::LEFT), true), Some(pointer(0)), "the drag does not go on");
    }

    #[test]
    fn after_the_view_stopped_mid_drag_the_next_press_counts() {
        let mut gate = described();
        gate.pass(pointer(buttons::LEFT), true);
        // As behind a lock: the local window forgets the button and never says
        // that it went up.
        gate.reset();
        gate.describe();
        assert_eq!(gate.pass(pointer(buttons::LEFT), true), Some(pointer(buttons::LEFT)));
    }

    #[test]
    fn positions_stay_within_the_window() {
        let mut gate = described();
        let far = WindowEvent::Pointer { x: -3.0, y: 1.5, buttons: 0, clicks: 0 };
        let edge = WindowEvent::Pointer { x: 0.0, y: 1.0, buttons: 0, clicks: 0 };
        assert_eq!(gate.pass(far, true), Some(edge));
        let phase = ScrollPhase::None;
        let odd = WindowEvent::Scroll { x: f32::NAN, y: f32::INFINITY, dx: 0.0, dy: 1.0, precise: false, phase };
        let even = WindowEvent::Scroll { x: 0.0, y: 1.0, dx: 0.0, dy: 1.0, precise: false, phase };
        assert_eq!(gate.pass(odd, true), Some(even));
    }
}
