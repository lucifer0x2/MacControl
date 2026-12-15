//! For tests: a remote window without its program, the viewer and the screen.
//! The view, the menu and the window are the real ones. The test gives them
//! AppKit's events, which are made here and posted nowhere, and reads what they
//! would send to the viewer.

use super::gate::Gate;
use super::identity::Identity;
use super::ui::Ui;
use super::{Delegate, Voice};
use crate::helper::{Cover, Event, FromWindow, Outgoing, Wire};
use macremote_proto::{ViewKey, WindowState};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags, NSEventType, NSView};
use objc2_foundation::{NSDate, NSPoint, NSProcessInfo, NSRunLoop, NSSize, NSString};
use std::sync::Arc;

pub struct Window {
    delegate: Retained<Delegate>,
    gate: Gate,
    out: Arc<Outgoing>,
}

/// How a key event gets to the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    /// AppKit finds it, past the view's shortcuts and the menu.
    App,
    /// As a shortcut or as a key, whatever AppKit would have made of it.
    Shortcut,
    Key,
}

#[derive(Debug, Clone, Copy)]
pub struct Stroke {
    /// What AppKit says of the key, which heeds Shift: `Q` rather than `q`.
    pub character: char,
    pub code: u16,
    /// As in `WindowEvent::Key`.
    pub flags: u32,
    pub repeats: bool,
    /// When it was pressed, in seconds since this Mac started. 0 stands for now.
    pub at: f64,
}

impl Window {
    /// On the main thread only.
    pub fn new(title: &str, app: &str, host: &str) -> Window {
        let mtm = MainThreadMarker::new().expect("must run on the main thread");
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let out: Arc<Outgoing> = Arc::default();
        let delegate = Delegate::new(Ui::new(mtm, Voice::to(out.clone())));
        let window = Window { delegate, gate: Gate::default(), out };
        let identity = Identity { title: title.into(), app: app.into(), host: host.into(), icon: None };
        window.ui().introduce(identity);
        // AppKit delivers keys only to a window that would have them if the app
        // were active. This one cannot be seen, and as the app does not come
        // forward it takes the keyboard from nobody.
        window.ui().window.setAlphaValue(0.0);
        window.ui().window.makeKeyAndOrderFront(None);
        window
    }

    fn ui(&self) -> &Ui {
        &self.delegate.ivars().ui
    }

    pub fn await_picture(&mut self, key: ViewKey) {
        self.gate.await_picture(key);
        self.ui().follow(self.gate.situation());
    }

    pub fn set_state(&mut self, key: ViewKey, state: WindowState) {
        self.gate.set_state(key, state);
        self.ui().follow(self.gate.situation());
    }

    pub fn shown(&mut self, key: ViewKey, number: u32) {
        self.gate.shown(Some((key, number)));
        self.ui().follow(self.gate.situation());
    }

    pub fn cover(&mut self, why: Cover) {
        self.gate.cover(why);
        self.ui().follow(self.gate.situation());
    }

    /// What it has said since the last time. Answers are left out.
    pub fn said(&self) -> Vec<Event> {
        let read = |message: Vec<u8>| match FromWindow::read(&mut message.as_slice()).expect("our own message") {
            FromWindow::Opened => Some(Event::Opened),
            FromWindow::Covers { width, height } => Some(Event::Covers { width, height }),
            FromWindow::Focus(on) => Some(Event::Focus(on)),
            FromWindow::Input(key, input) => Some(Event::Input(key, input)),
            FromWindow::Resize { key, request, points } => Some(Event::Resize { key, request, points }),
            FromWindow::ListMenus { key, request } => Some(Event::ListMenus { key, request }),
            FromWindow::PressMenu { key, request, path, title } => Some(Event::PressMenu { key, request, path, title }),
            FromWindow::Answer { .. } | FromWindow::Closed => None,
        };
        self.out.take().into_iter().filter_map(read).collect()
    }

    pub fn key(&self, stroke: Stroke, down: bool, way: Way) {
        let kind = if down { NSEventType::KeyDown } else { NSEventType::KeyUp };
        let event = self.event(kind, &stroke.character.to_string(), stroke);
        match way {
            Way::App => NSApplication::sharedApplication(self.ui().window.mtm()).sendEvent(&event),
            Way::Shortcut => drop(self.view().performKeyEquivalent(&event)),
            Way::Key if down => self.view().keyDown(&event),
            Way::Key => self.view().keyUp(&event),
        }
    }

    /// A modifier key goes down or up, after which these are down.
    pub fn modifiers(&self, code: u16, flags: u32) {
        let stroke = Stroke { character: ' ', code, flags, repeats: false, at: 0.0 };
        self.view().flagsChanged(&self.event(NSEventType::FlagsChanged, "", stroke));
    }

    fn event(&self, kind: NSEventType, text: &str, stroke: Stroke) -> Retained<NSEvent> {
        let (text, number) = (NSString::from_str(text), self.ui().window.windowNumber());
        let flags = NSEventModifierFlags(stroke.flags as usize);
        let at = if stroke.at == 0.0 { NSProcessInfo::processInfo().systemUptime() } else { stroke.at };
        NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind, NSPoint::ZERO, flags, at, number, None, &text, &text, stroke.repeats, stroke.code,
        )
        .expect("a key event")
    }

    fn view(&self) -> Retained<NSView> {
        let first = self.ui().window.firstResponder().expect("the view has the keys");
        first.downcast().expect("it is a view")
    }

    /// The user presses or releases the left button, at 0..1 from the left and from
    /// the top of the content.
    pub fn button(&self, x: f64, y: f64, down: bool) {
        let (kind, number) = match down {
            true => (NSEventType::LeftMouseDown, 1),
            false => (NSEventType::LeftMouseUp, 1),
        };
        let (width, height) = self.content();
        let (at, window) = (NSPoint::new(x * width, (1.0 - y) * height), self.ui().window.windowNumber());
        let (flags, now) = (NSEventModifierFlags::empty(), NSProcessInfo::processInfo().systemUptime());
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind, at, flags, now, window, None, 0, number, 1.0,
        )
        .expect("a mouse event");
        if down {
            self.view().mouseDown(&event)
        } else {
            self.view().mouseUp(&event)
        }
    }

    /// The window becomes the one with the keyboard, or no longer is.
    pub fn focus(&self, on: bool) {
        self.ui().focus(on);
    }

    /// All that the window says over its picture.
    pub fn words(&self) -> String {
        self.ui().words()
    }

    /// Lets time pass for AppKit.
    pub fn wait(&self, seconds: f64) {
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
    }

    /// The user gives the window's content this size.
    pub fn resize(&self, width: f64, height: f64) {
        self.ui().window.setContentSize(NSSize::new(width, height));
    }

    pub fn content(&self) -> (f64, f64) {
        let window = &self.ui().window;
        let size = window.contentRectForFrameRect(window.frame()).size;
        (size.width, size.height)
    }

    /// The user puts the window's lower left corner there.
    pub fn move_to(&self, x: f64, y: f64) {
        self.ui().window.setFrameOrigin(NSPoint::new(x, y));
    }

    /// Where its upper left corner is, which stays when the size changes.
    pub fn corner(&self) -> (f64, f64) {
        let frame = self.ui().window.frame();
        (frame.origin.x, frame.origin.y + frame.size.height)
    }

    pub fn title(&self) -> String {
        self.ui().window.title().to_string()
    }

    /// The titles of all menus and their items.
    pub fn menu(&self) -> Vec<String> {
        let app = NSApplication::sharedApplication(self.ui().window.mtm());
        let menus = app.mainMenu().into_iter().flat_map(|menu| menu.itemArray().to_vec());
        let items = menus.filter_map(|holder| holder.submenu());
        items
            .flat_map(|menu| [vec![menu.title()], menu.itemArray().iter().map(|item| item.title()).collect()].concat())
            .map(|title| title.to_string())
            .collect()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.ui().window.orderOut(None);
    }
}
