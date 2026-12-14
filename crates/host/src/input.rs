//! Turns the viewer's input messages into CGEvents posted at the HID tap.
//! Needs the Accessibility grant; without it the events are silently dropped.

use crate::log;
use macremote_proto::{buttons, InputEvent};
use objc2_core_foundation::{CFRetained, CGPoint};
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMainDisplayID, CGMouseButton, CGPreflightPostEventAccess, CGRequestPostEventAccess,
    CGScrollEventUnit,
};

/// Whether this process may post events. `request` also asks the system to
/// show its prompt and list the app under Accessibility.
pub fn access_granted(request: bool) -> bool {
    CGPreflightPostEventAccess() || (request && CGRequestPostEventAccess())
}

/// Any letter key (this is A): only whether it gets a character matters.
const LETTER_KEY: u16 = 0;

/// Makes key events carry the character they type. A key event takes it from
/// the keyboard layout when it is created, but only once the process has
/// created one on its main thread; until then events made on other threads
/// carry none, and an input method that reads the character from the event
/// (OpenUnikey) lets every key through untouched. Call on the main thread.
pub fn load_keyboard_layout() {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    let _ = CGEvent::new_keyboard_event(source.as_deref(), LETTER_KEY, true);
}

pub struct Injector {
    source: Option<CFRetained<CGEventSource>>,
    held: u8,
    /// Keys that are down, in the order they were pressed.
    keys: Vec<u16>,
    last: CGPoint,
    /// Whether this session has looked at what its first pointer event did.
    checked: bool,
}

/// Posting is asynchronous; the pointer is read back after this long.
const CHECK_AFTER: std::time::Duration = std::time::Duration::from_millis(50);

/// (bit, CG button, down, up, dragged)
const BUTTONS: [(u8, CGMouseButton, CGEventType, CGEventType, CGEventType); 3] = [
    (
        buttons::LEFT,
        CGMouseButton::Left,
        CGEventType::LeftMouseDown,
        CGEventType::LeftMouseUp,
        CGEventType::LeftMouseDragged,
    ),
    (
        buttons::RIGHT,
        CGMouseButton::Right,
        CGEventType::RightMouseDown,
        CGEventType::RightMouseUp,
        CGEventType::RightMouseDragged,
    ),
    (
        buttons::MIDDLE,
        CGMouseButton::Center,
        CGEventType::OtherMouseDown,
        CGEventType::OtherMouseUp,
        CGEventType::OtherMouseDragged,
    ),
];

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

/// Keeps `held` in step with a key event. A key that repeats is down once.
fn note_key(held: &mut Vec<u16>, code: u16, down: bool) {
    held.retain(|other| *other != code);
    if down {
        held.push(code);
    }
}

impl Injector {
    pub fn new() -> Injector {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
        check_key_characters(source.as_deref());
        Injector { source, held: 0, keys: Vec::new(), last: CGPoint { x: 0.0, y: 0.0 }, checked: false }
    }

    pub fn handle(&mut self, event: InputEvent) {
        match event {
            InputEvent::Key { code, down, flags } => {
                note_key(&mut self.keys, code, down);
                self.key(code, down, flags);
            }
            InputEvent::Pointer { x, y, buttons, clicks } => self.pointer(x, y, buttons, clicks),
            InputEvent::Scroll { dx, dy, precise } => self.scroll(dx, dy, precise),
        }
    }

    /// Releases every key and button still held, so that neither a pause nor a
    /// dropped connection leaves the host with a key down or in mid-drag. The
    /// last key goes first: a modifier is pressed before what it modifies.
    pub fn release_all(&mut self) {
        for code in std::mem::take(&mut self.keys).into_iter().rev() {
            self.key(code, false, 0);
        }
        if self.held != 0 {
            let (x, y) = self.normalised(self.last);
            self.pointer(x, y, 0, 1);
        }
    }

    fn key(&self, code: u16, down: bool, flags: u32) {
        let event = CGEvent::new_keyboard_event(self.source.as_deref(), code, down);
        CGEvent::set_flags(event.as_deref(), CGEventFlags(flags as u64));
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
    }

    fn pointer(&mut self, x: f32, y: f32, now_held: u8, clicks: u8) {
        let bounds = CGDisplayBounds(CGMainDisplayID());
        let at = CGPoint {
            x: bounds.origin.x + (x.clamp(0.0, 1.0) as f64) * (bounds.size.width - 1.0),
            y: bounds.origin.y + (y.clamp(0.0, 1.0) as f64) * (bounds.size.height - 1.0),
        };
        let changed = now_held ^ self.held;
        if changed == 0 {
            let dragging = BUTTONS.iter().find(|b| now_held & b.0 != 0);
            let (kind, button) = dragging.map_or((CGEventType::MouseMoved, CGMouseButton::Left), |b| (b.4, b.1));
            self.post_mouse(kind, button, at, 0);
        } else {
            for (bit, button, down, up, _) in BUTTONS {
                if changed & bit != 0 {
                    let kind = if now_held & bit != 0 { down } else { up };
                    self.post_mouse(kind, button, at, clicks.max(1));
                }
            }
        }
        self.held = now_held;
        self.last = at;
        if !self.checked {
            self.checked = true;
            self.check(at);
        }
    }

    /// Without the Accessibility grant events are dropped without an error,
    /// so the first pointer event of a session is checked against where the
    /// pointer then is, and the outcome logged.
    fn check(&self, asked: CGPoint) {
        std::thread::sleep(CHECK_AFTER);
        let now = CGEvent::location(CGEvent::new(None).as_deref());
        let arrived = (now.x - asked.x).abs() <= 2.0 && (now.y - asked.y).abs() <= 2.0;
        let line = format!(
            "input check: pointer asked to {:.0},{:.0} is at {:.0},{:.0}: {}",
            asked.x,
            asked.y,
            now.x,
            now.y,
            if arrived { "events are delivered" } else { "events are NOT delivered (Accessibility grant?)" }
        );
        if arrived {
            log::info(&line);
        } else {
            log::warn(&line);
        }
    }

    fn post_mouse(&self, kind: CGEventType, button: CGMouseButton, at: CGPoint, clicks: u8) {
        let event = CGEvent::new_mouse_event(self.source.as_deref(), kind, at, button);
        let e = event.as_deref();
        CGEvent::set_integer_value_field(e, CGEventField::MouseEventDeltaX, (at.x - self.last.x) as i64);
        CGEvent::set_integer_value_field(e, CGEventField::MouseEventDeltaY, (at.y - self.last.y) as i64);
        if clicks > 0 {
            CGEvent::set_integer_value_field(e, CGEventField::MouseEventClickState, clicks as i64);
        }
        CGEvent::post(CGEventTapLocation::HIDEventTap, e);
    }

    fn scroll(&self, dx: f32, dy: f32, precise: bool) {
        let unit = if precise { CGScrollEventUnit::Pixel } else { CGScrollEventUnit::Line };
        let event =
            CGEvent::new_scroll_wheel_event2(self.source.as_deref(), unit, 2, dy.round() as i32, dx.round() as i32, 0);
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
    }

    fn normalised(&self, at: CGPoint) -> (f32, f32) {
        let bounds = CGDisplayBounds(CGMainDisplayID());
        (
            ((at.x - bounds.origin.x) / (bounds.size.width - 1.0).max(1.0)) as f32,
            ((at.y - bounds.origin.y) / (bounds.size.height - 1.0).max(1.0)) as f32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
