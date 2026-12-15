//! Posts events at the HID tap, where a keyboard's and a mouse's come in too:
//! input methods see them there and nowhere later.

use super::fingers::{Act, Button, Post};
use crate::log;
use crate::window::Point;
use macremote_proto::ScrollPhase;
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGEventType,
    CGMouseButton, CGScrollEventUnit, CGScrollPhase,
};

/// Any letter key (this is A): only whether it gets a character matters.
pub const LETTER_KEY: u16 = 0;

/// Posts whatever it is given. Whoever posts for a single window has to have
/// asked whether the screen is locked directly before, as `window::aim` does:
/// asking here would take time between that check and the delivery.
pub struct Hid {
    source: Option<CFRetained<CGEventSource>>,
}

impl Hid {
    pub fn new() -> Hid {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
        check_key_characters(source.as_deref());
        Hid { source }
    }

    /// `number` can be read from the event where it arrives; 0 is no number.
    pub fn post_numbered(&self, act: &Act, number: i64) {
        let event = self.event(act);
        if number != 0 {
            CGEvent::set_integer_value_field(event.as_deref(), CGEventField::EventSourceUserData, number);
        }
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
    }

    fn event(&self, act: &Act) -> Option<CFRetained<CGEvent>> {
        match *act {
            Act::Key { code, down, flags } => {
                let event = CGEvent::new_keyboard_event(self.source.as_deref(), code, down);
                CGEvent::set_flags(event.as_deref(), CGEventFlags(flags as u64));
                event
            }
            Act::Move { at, by, held } => {
                let (kind, button) = held.map_or((CGEventType::MouseMoved, CGMouseButton::Left), |held| {
                    let (button, _, _, dragged) = kinds(held);
                    (dragged, button)
                });
                self.mouse(kind, button, at, by, 0)
            }
            Act::Button { button, down, at, by, clicks } => {
                let (button, pressed, released, _) = kinds(button);
                self.mouse(if down { pressed } else { released }, button, at, by, clicks)
            }
            Act::Scroll { at, dx, dy, precise, phase } => {
                let unit = if precise { CGScrollEventUnit::Pixel } else { CGScrollEventUnit::Line };
                let (dx, dy) = (dx.round() as i32, dy.round() as i32);
                let event = CGEvent::new_scroll_wheel_event2(self.source.as_deref(), unit, 2, dy, dx, 0);
                if let Some(at) = at {
                    CGEvent::set_location(event.as_deref(), CGPoint { x: at.x, y: at.y });
                }
                if let Some(phase) = cg_phase(phase) {
                    let field = CGEventField::ScrollWheelEventScrollPhase;
                    CGEvent::set_integer_value_field(event.as_deref(), field, phase.0.into());
                }
                event
            }
        }
    }

    fn mouse(
        &self,
        kind: CGEventType,
        button: CGMouseButton,
        at: Point,
        by: (i64, i64),
        clicks: u8,
    ) -> Option<CFRetained<CGEvent>> {
        let event = CGEvent::new_mouse_event(self.source.as_deref(), kind, CGPoint { x: at.x, y: at.y }, button);
        let e = event.as_deref();
        CGEvent::set_integer_value_field(e, CGEventField::MouseEventDeltaX, by.0);
        CGEvent::set_integer_value_field(e, CGEventField::MouseEventDeltaY, by.1);
        if clicks > 0 {
            CGEvent::set_integer_value_field(e, CGEventField::MouseEventClickState, clicks as i64);
        }
        event
    }
}

impl Post for Hid {
    fn post(&mut self, act: &Act) {
        self.post_numbered(act, 0);
    }
    fn pointer(&self) -> Point {
        let now = CGEvent::location(CGEvent::new(None).as_deref());
        Point { x: now.x, y: now.y }
    }
}

/// The phase of a gesture as CoreGraphics has it. Its momentum is left to this
/// Mac, which adds it once a gesture has ended.
fn cg_phase(phase: ScrollPhase) -> Option<CGScrollPhase> {
    Some(match phase {
        ScrollPhase::None => return None,
        ScrollPhase::MayBegin => CGScrollPhase::MayBegin,
        ScrollPhase::Began => CGScrollPhase::Began,
        ScrollPhase::Changed => CGScrollPhase::Changed,
        ScrollPhase::Ended => CGScrollPhase::Ended,
        ScrollPhase::Cancelled => CGScrollPhase::Cancelled,
    })
}

/// CoreGraphics' button, and its events for down, up and dragged.
fn kinds(button: Button) -> (CGMouseButton, CGEventType, CGEventType, CGEventType) {
    match button {
        Button::Left => {
            (CGMouseButton::Left, CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGEventType::LeftMouseDragged)
        }
        Button::Right => (
            CGMouseButton::Right,
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGEventType::RightMouseDragged,
        ),
        Button::Middle => (
            CGMouseButton::Center,
            CGEventType::OtherMouseDown,
            CGEventType::OtherMouseUp,
            CGEventType::OtherMouseDragged,
        ),
    }
}

/// Logs whether a key event made on this thread carries its character (see
/// `load_keyboard_layout`); the event is not posted.
fn check_key_characters(source: Option<&CGEventSource>) {
    let event = CGEvent::new_keyboard_event(source, LETTER_KEY, true);
    let (mut length, mut text) = (0, [0u16; 4]);
    // SAFETY: `text` has room for the four units asked for.
    unsafe { CGEvent::keyboard_get_unicode_string(event.as_deref(), 4, &mut length, text.as_mut_ptr()) };
    if length > 0 {
        log::info("input check: key events carry their character");
    } else {
        log::warn("input check: key events carry NO character; an input method on this Mac will not act on them");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part of the gap between the check and the delivery that is ours.
    /// Nothing is posted: the events are made and dropped.
    #[test]
    #[ignore = "measures the Mac it runs on"]
    fn hw_what_is_done_between_the_check_and_the_delivery() {
        let hid = Hid::new();
        let at = Point { x: 1.0, y: 1.0 };
        let key = Act::Key { code: LETTER_KEY, down: true, flags: 0 };
        for (name, act) in [("key", key), ("move", Act::Move { at, by: (0, 0), held: None })] {
            let mut times = Vec::new();
            for _ in 0..500 {
                let began = std::time::Instant::now();
                assert!(hid.event(&act).is_some());
                times.push(began.elapsed().as_micros());
            }
            times.sort_unstable();
            println!("making a {name}: p50 {} us, p99 {} us", times[250], times[495]);
        }
    }
}
