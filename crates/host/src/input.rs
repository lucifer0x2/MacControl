//! Turns the viewer's input for the desktop into events at the HID tap. Needs
//! the Accessibility grant; without it the events are silently dropped.
//!
//! Input for a single window is in `session::window_input`; both press and
//! release through `fingers` and post with `hid`.

pub mod fingers;
pub mod hid;

use crate::log;
use crate::window::Point;
use fingers::{Fingers, Post};
use hid::{Hid, LETTER_KEY};
use macremote_proto::InputEvent;
use objc2_core_foundation::CGRect;
use objc2_core_graphics::{
    CGDisplayBounds, CGEvent, CGEventSource, CGEventSourceStateID, CGMainDisplayID, CGPreflightPostEventAccess,
    CGRequestPostEventAccess,
};

/// Whether this process may post events. `request` also asks the system to
/// show its prompt and list the app under Accessibility.
pub fn access_granted(request: bool) -> bool {
    CGPreflightPostEventAccess() || (request && CGRequestPostEventAccess())
}

/// Makes key events carry the character they type. A key event takes it from
/// the keyboard layout when it is created, but only once the process has
/// created one on its main thread; until then events made on other threads
/// carry none, and an input method that reads the character from the event
/// (OpenUnikey) lets every key through untouched. Call on the main thread.
pub fn load_keyboard_layout() {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
    let _ = CGEvent::new_keyboard_event(source.as_deref(), LETTER_KEY, true);
}

/// Posting is asynchronous; the pointer is read back after this long.
const CHECK_AFTER: std::time::Duration = std::time::Duration::from_millis(50);

/// The desktop's hands: what is pressed, and where on the display.
pub struct Injector<P = Hid> {
    fingers: Fingers<P>,
    display: fn() -> CGRect,
    /// Whether this session has looked at what its first pointer event did.
    checked: bool,
}

impl Injector {
    pub fn new() -> Injector {
        let display = || CGDisplayBounds(CGMainDisplayID());
        Injector { fingers: Fingers::new(Hid::new()), display, checked: false }
    }
}

impl<P: Post> Injector<P> {
    pub fn handle(&mut self, event: InputEvent) {
        match event {
            InputEvent::Key { code, down, flags } => self.fingers.key(code, down, flags),
            InputEvent::Pointer { x, y, buttons, clicks } => self.pointer(x, y, buttons, clicks),
            InputEvent::Scroll { dx, dy, precise } => self.fingers.scroll(dx, dy, precise),
        }
    }

    /// Releases every key and button still held, so that neither a pause nor a
    /// dropped connection leaves the host with a key down or in mid-drag.
    pub fn release_all(&mut self) {
        self.fingers.release_keys();
        if self.fingers.buttons() != 0 {
            let (x, y) = self.normalised(self.fingers.at());
            self.pointer(x, y, 0, 1);
        }
    }

    fn pointer(&mut self, x: f32, y: f32, buttons: u8, clicks: u8) {
        let bounds = (self.display)();
        let at = Point {
            x: bounds.origin.x + (x.clamp(0.0, 1.0) as f64) * (bounds.size.width - 1.0),
            y: bounds.origin.y + (y.clamp(0.0, 1.0) as f64) * (bounds.size.height - 1.0),
        };
        self.fingers.pointer(at, buttons, clicks);
        if !self.checked {
            self.checked = true;
            self.check(at);
        }
    }

    /// Without the Accessibility grant events are dropped without an error,
    /// so the first pointer event of a session is checked against where the
    /// pointer then is, and the outcome logged.
    fn check(&self, asked: Point) {
        std::thread::sleep(CHECK_AFTER);
        let now = self.fingers.pointer_now();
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

    fn normalised(&self, at: Point) -> (f32, f32) {
        let bounds = (self.display)();
        (
            ((at.x - bounds.origin.x) / (bounds.size.width - 1.0).max(1.0)) as f32,
            ((at.y - bounds.origin.y) / (bounds.size.height - 1.0).max(1.0)) as f32,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::fingers::tests::{point, Recorder};
    use super::fingers::{Act, Button};
    use super::*;
    use macremote_proto::buttons::{LEFT, RIGHT};
    use macremote_proto::ScrollPhase;
    use objc2_core_foundation::{CGPoint, CGSize};

    /// A display left of the origin, 101 by 51 points.
    fn start() -> (Injector<Recorder>, Recorder) {
        let recorder = Recorder::default();
        let display = || CGRect { origin: CGPoint { x: -200.0, y: 10.0 }, size: CGSize { width: 101.0, height: 51.0 } };
        (Injector { fingers: Fingers::new(recorder.clone()), display, checked: true }, recorder)
    }

    fn pointer(x: f32, y: f32, buttons: u8, clicks: u8) -> InputEvent {
        InputEvent::Pointer { x, y, buttons, clicks }
    }

    #[test]
    fn the_desktop_takes_every_event_wherever_it_points() {
        let (mut injector, recorder) = start();
        for event in [
            InputEvent::Key { code: 55, down: true, flags: 0x10_0000 },
            InputEvent::Key { code: 9, down: true, flags: 0x10_0000 },
            InputEvent::Key { code: 9, down: false, flags: 0x10_0000 },
            InputEvent::Key { code: 3, down: false, flags: 0 },
            pointer(0.5, 0.5, 0, 0),
            pointer(2.0, -1.0, LEFT, 2),
            InputEvent::Scroll { dx: 1.5, dy: -2.0, precise: true },
        ] {
            injector.handle(event);
        }
        let key = |code, down, flags| Act::Key { code, down, flags };
        let (middle, corner) = (point(-150.0, 35.0), point(-100.0, 10.0));
        assert_eq!(
            recorder.take(),
            [
                key(55, true, 0x10_0000),
                key(9, true, 0x10_0000),
                key(9, false, 0x10_0000),
                key(3, false, 0), // also one whose press came before the session
                Act::Move { at: middle, by: (-150, 35), held: None },
                Act::Button { button: Button::Left, down: true, at: corner, by: (50, -25), clicks: 2 },
                Act::Scroll { at: None, dx: 1.5, dy: -2.0, precise: true, phase: ScrollPhase::None },
            ]
        );
    }

    #[test]
    fn at_the_end_keys_go_up_in_reverse_and_then_the_buttons_where_they_are() {
        let (mut injector, recorder) = start();
        injector.handle(InputEvent::Key { code: 55, down: true, flags: 1 });
        injector.handle(InputEvent::Key { code: 8, down: true, flags: 1 });
        injector.handle(pointer(0.5, 0.5, LEFT | RIGHT, 1));
        recorder.take();
        injector.release_all();
        let up = |button| Act::Button { button, down: false, at: point(-150.0, 35.0), by: (0, 0), clicks: 1 };
        let keys = [8, 55].map(|code| Act::Key { code, down: false, flags: 0 });
        assert_eq!(recorder.take(), [keys[0], keys[1], up(Button::Left), up(Button::Right)]);
        injector.release_all();
        assert_eq!(recorder.take(), [], "only once");
    }
}
