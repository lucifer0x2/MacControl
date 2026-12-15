//! The view with the picture: turns what the user does in it into input for the
//! host's window.

mod keyboard;
mod scrolling;

use super::gate::Situation;
use super::hands::{Hands, Spot};
use super::keys::close_shortcut;
use super::pause::Pause;
use super::Voice;
use crate::helper::FromWindow;
use keyboard::moment;
use macremote_proto::{buttons, WindowEvent, WindowInput};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSTrackingArea, NSTrackingAreaOptions, NSView};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::cell::{Cell, RefCell};

pub(super) struct Ivars {
    voice: Voice,
    situation: Cell<Situation>,
    hands: RefCell<Hands>,
    pause: RefCell<Pause>,
}

define_class!(
    // SAFETY: NSView allows subclassing; `RemoteView` has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteWindowView"]
    #[ivars = Ivars]
    pub(super) struct RemoteView;

    unsafe impl NSObjectProtocol for RemoteView {}

    impl RemoteView {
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
            self.modifier(event);
        }

        /// Shortcuts with Command arrive here before the menu sees them. What
        /// stays on this Mac is left to the menu, and comes back as a key if
        /// that has no item for it.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.shortcut(event)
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
            self.moved(event);
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }
        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }
        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let Some(phase) = scrolling::phase(event) else { return };
            let Some(at) = self.spot(event) else { return };
            let by = (event.scrollingDeltaX() as f32, event.scrollingDeltaY() as f32);
            let (precise, taken) = (event.hasPreciseScrollingDeltas(), self.takes_pointer());
            let event = self.ivars().hands.borrow_mut().scroll(at, by, precise, phase, taken);
            self.send(event);
        }
    }
);

impl RemoteView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, voice: Voice) -> Retained<RemoteView> {
        let ivars = Ivars { voice, situation: Cell::default(), hands: RefCell::default(), pause: RefCell::default() };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSView's designated initialiser.
        let view: Retained<RemoteView> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: the view owns the tracking area and is its owner object.
        let area = unsafe {
            let area = NSTrackingArea::alloc();
            NSTrackingArea::initWithRect_options_owner_userInfo(area, frame, options, Some(&view), None)
        };
        view.addTrackingArea(&area);
        view
    }

    /// Lets go of what the window does not take any more.
    pub fn set_situation(&self, situation: Situation) {
        let before = self.ivars().situation.replace(situation).state.map(|(key, _)| key);
        if before != situation.state.map(|(key, _)| key) {
            self.ivars().hands.borrow_mut().forget();
        }
        let events = self.ivars().hands.borrow_mut().let_go(situation.control());
        self.send(events);
    }

    /// Lets go of everything, as another window gets the keys now.
    pub fn let_go(&self) {
        let events = self.ivars().hands.borrow_mut().let_go(None);
        self.send(events);
    }

    /// Asks the app on the host to close the window, as its user would.
    pub fn close_on_host(&self) {
        self.send(close_shortcut());
    }

    /// The part of the view that the picture covers, in the middle and in its
    /// own shape, as the video layer has it.
    fn picture_rect(&self) -> Option<NSRect> {
        let (_, state) = self.ivars().situation.get().state?;
        let (width, height) = (f64::from(state.pixels.width()), f64::from(state.pixels.height()));
        let all = self.bounds().size;
        let scale = (all.width / width).min(all.height / height);
        let size = NSSize::new(width * scale, height * scale);
        let origin = NSPoint::new((all.width - size.width) / 2.0, (all.height - size.height) / 2.0);
        (scale > 0.0).then_some(NSRect::new(origin, size))
    }

    fn spot(&self, event: &NSEvent) -> Option<Spot> {
        let rect = self.picture_rect()?;
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        // AppKit's origin is bottom-left, the host's top-left.
        let y = 1.0 - (at.y - rect.origin.y) / rect.size.height;
        Some(Spot { x: (at.x - rect.origin.x) / rect.size.width, y })
    }

    fn takes_pointer(&self) -> bool {
        self.ivars().situation.get().takes_pointer()
    }

    fn button(&self, event: &NSEvent, bit: u8, down: bool) {
        let Some(at) = self.spot(event) else { return };
        let clicks = event.clickCount().clamp(1, 255) as u8;
        let sent = self.ivars().hands.borrow_mut().button(at, bit, down, clicks, self.takes_pointer());
        match sent {
            Some(_) if down => self.begin_anew(),
            None if down && at.inside() => self.ivars().pause.borrow_mut().lost_click(moment(event)),
            _ => {}
        }
        self.send(sent);
    }

    fn moved(&self, event: &NSEvent) {
        let Some(at) = self.spot(event) else { return };
        let event = self.ivars().hands.borrow_mut().moved(at, self.takes_pointer());
        self.send(event);
    }

    fn send(&self, events: impl IntoIterator<Item = WindowEvent>) {
        let Some((key, state)) = self.ivars().situation.get().state else { return };
        for event in events {
            self.ivars().voice.say(FromWindow::Input(key, WindowInput { geometry: state.geometry, event }));
        }
    }
}
