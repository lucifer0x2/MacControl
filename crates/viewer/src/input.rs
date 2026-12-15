//! The content view: shows the video layer and turns key, pointer and scroll
//! events into `Input` messages.
//!
//! Every key goes to the host, including Command shortcuts, so the viewer is
//! closed with its window button. Shortcuts macOS itself takes first (Cmd-Tab,
//! Spotlight) never reach this view.

use crate::net::Link;
use crate::window::keys::modifier_is_down;
use macremote_proto::{buttons, InputEvent};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSCursor, NSEvent, NSEventModifierFlags, NSTrackingArea, NSTrackingAreaOptions, NSView};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::cell::Cell;
use std::sync::Arc;

pub struct Ivars {
    link: Arc<Link>,
    /// Size of the host's display; the video is shown aspect-fit.
    video: Cell<(f64, f64)>,
    held: Cell<u8>,
    hide_cursor: Cell<bool>,
    cursor_hidden: Cell<bool>,
}

define_class!(
    // SAFETY: NSView allows subclassing; `VideoView` has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteVideoView"]
    #[ivars = Ivars]
    pub struct VideoView;

    unsafe impl NSObjectProtocol for VideoView {}

    impl VideoView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.key(event, true);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            self.key(event, false);
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            if let Some(change) = modifier_change(event.keyCode(), event.modifierFlags()) {
                self.send(change);
            }
        }

        /// Command shortcuts arrive here and get no key-up from AppKit, so
        /// both halves are sent at once.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let focused = self.window().is_some_and(|w| {
                w.isKeyWindow() && w.firstResponder().is_some_and(|r| std::ptr::eq(&*r as *const _ as *const u8, self as *const _ as *const u8))
            });
            if focused {
                self.key(event, true);
                self.key(event, false);
            }
            focused
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.button(event, buttons::LEFT, true);
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.button(event, buttons::LEFT, false);
        }
        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.button(event, buttons::RIGHT, true);
        }
        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.button(event, buttons::RIGHT, false);
        }
        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.button(event, buttons::MIDDLE, true);
        }
        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.button(event, buttons::MIDDLE, false);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.pointer(event, 0);
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event, 0);
        }
        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event, 0);
        }
        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.pointer(event, 0);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let (dx, dy) = (event.scrollingDeltaX() as f32, event.scrollingDeltaY() as f32);
            if dx != 0.0 || dy != 0.0 {
                let precise = event.hasPreciseScrollingDeltas();
                self.send(InputEvent::Scroll { dx, dy, precise });
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.set_cursor_hidden(self.ivars().hide_cursor.get());
        }
        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.set_cursor_hidden(false);
        }
    }
);

impl VideoView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, link: Arc<Link>) -> Retained<VideoView> {
        let ivars = Ivars {
            link,
            video: Cell::new((16.0, 10.0)),
            held: Cell::new(0),
            hide_cursor: Cell::new(false),
            cursor_hidden: Cell::new(false),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSView's designated initialiser.
        let view: Retained<VideoView> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view owns the tracking area and is its owner object.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                frame,
                options,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
        view
    }

    pub fn set_video_size(&self, width: u32, height: u32) {
        self.ivars().video.set((width.max(1) as f64, height.max(1) as f64));
    }

    /// While video is flowing the host's cursor is in the picture, so the
    /// local one is hidden over the view.
    pub fn set_hide_cursor(&self, hide: bool) {
        self.ivars().hide_cursor.set(hide);
        if !hide {
            self.set_cursor_hidden(false);
        }
    }

    /// The view leaves the window, and will not hear of it when the user
    /// releases a button. Keys need nothing: their events say it all.
    pub fn let_go(&self) {
        self.ivars().held.set(0);
        self.set_hide_cursor(false);
    }

    /// Hides the cursor if it is over the view already: AppKit reports only one
    /// that comes in after the view has taken its place in the window.
    pub fn take_over_pointer(&self) {
        let Some(window) = self.window().filter(|window| window.isKeyWindow()) else { return };
        let at = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
        if self.mouse_inRect(at, self.bounds()) {
            self.set_cursor_hidden(self.ivars().hide_cursor.get());
        }
    }

    /// The part of the view the video covers (aspect-fit, centred).
    pub fn video_rect(&self) -> NSRect {
        let bounds = self.bounds();
        let (vw, vh) = self.ivars().video.get();
        let scale = (bounds.size.width / vw).min(bounds.size.height / vh);
        let size = NSSize::new(vw * scale, vh * scale);
        let origin = NSPoint::new((bounds.size.width - size.width) / 2.0, (bounds.size.height - size.height) / 2.0);
        NSRect::new(origin, size)
    }

    fn set_cursor_hidden(&self, hidden: bool) {
        if self.ivars().cursor_hidden.replace(hidden) != hidden {
            if hidden {
                NSCursor::hide();
            } else {
                NSCursor::unhide();
            }
        }
    }

    fn send(&self, event: InputEvent) {
        self.ivars().link.desktop_input(event);
    }

    fn key(&self, event: &NSEvent, down: bool) {
        self.send(key_event(event.keyCode(), down, event.modifierFlags()));
    }

    fn button(&self, event: &NSEvent, bit: u8, down: bool) {
        let held = self.ivars().held.get();
        self.ivars().held.set(if down { held | bit } else { held & !bit });
        self.pointer(event, event.clickCount().clamp(1, 255) as u8);
    }

    fn pointer(&self, event: &NSEvent, clicks: u8) {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let rect = self.video_rect();
        if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
            return;
        }
        // AppKit's origin is bottom-left, the host's top-left.
        let x = ((at.x - rect.origin.x) / rect.size.width).clamp(0.0, 1.0) as f32;
        let y = (1.0 - (at.y - rect.origin.y) / rect.size.height).clamp(0.0, 1.0) as f32;
        self.send(InputEvent::Pointer { x, y, buttons: self.ivars().held.get(), clicks });
    }
}

/// The host gets none of the bits that tell the left key of a pair from the
/// right one: the code says that.
fn key_event(code: u16, down: bool, flags: NSEventModifierFlags) -> InputEvent {
    let flags = (flags & NSEventModifierFlags::DeviceIndependentFlagsMask).0 as u32;
    InputEvent::Key { code, down, flags }
}

/// What became of a modifier key now that `flags` have changed; `None` for any
/// other key.
fn modifier_change(code: u16, flags: NSEventModifierFlags) -> Option<InputEvent> {
    modifier_is_down(code, flags.0 as u32).map(|down| key_event(code, down, flags))
}

#[cfg(test)]
mod tests;
