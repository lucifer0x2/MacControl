//! For tests: the app without its event loop and without a screen. The test
//! stands in for the user, with the commands that the menus and buttons send,
//! and looks at the pictures of the window.

use super::delegate::Delegate;
use super::picker::Picker;
use super::ui::Ui;
use super::{build, Start, WindowOpener};
use crate::net::{Dial, Link};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSBitmapImageFileType, NSControlStateValueOn, NSMenuItem, NSView, NSWindow};
use objc2_foundation::{NSDate, NSDictionary, NSObjectProtocol, NSRunLoop, NSSize, NSString};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct App(Retained<Delegate>);

/// An item of the menu Session.
#[derive(Debug, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    pub enabled: bool,
    pub on: bool,
}

impl App {
    /// On the main thread only. Nothing is connected, and nothing of this Mac is
    /// used but the recent hosts in `$HOME`.
    pub fn new(start: Start, opener: Box<dyn WindowOpener>) -> App {
        let mtm = MainThreadMarker::new().expect("must run on the main thread");
        let _ = NSApplication::sharedApplication(mtm);
        let app = App(build(mtm, start, opener));
        app.ui().link.start(None, Arc::new(app.ui().proxy.clone()));
        app.ui().show_form(None);
        app
    }

    fn ui(&self) -> &Ui {
        self.0.ui().expect("built with it")
    }

    pub fn link(&self) -> &Arc<Link> {
        &self.ui().link
    }

    /// As the Connect button does, over `dial`.
    pub fn connect(&self, dial: impl Dial + 'static) {
        self.ui().expect(dial.host());
        self.link().connect(dial, false);
    }

    /// What a button or a menu item sends to the app, such as `pauseSession:`.
    pub fn command(&self, action: Sel) {
        let nobody: Option<&AnyObject> = None;
        // SAFETY: the delegate's actions take the sender and return nothing.
        let _: *mut AnyObject = unsafe { msg_send![&*self.0, performSelector: action, withObject: nobody] };
    }

    pub fn type_in_search(&self, text: &str) {
        self.picker().type_in(text);
    }

    /// Return in the picker.
    pub fn open_selected(&self) {
        let nobody: Option<&AnyObject> = None;
        // SAFETY: an action of the picker's.
        let _: () = unsafe { msg_send![self.picker(), openPicked: nobody] };
    }

    /// The user clicks the window's red button. Returns whether it would close.
    pub fn close_window(&self) -> bool {
        self.ui().may_close()
    }

    pub fn is_window_hidden(&self) -> bool {
        self.ui().hidden.get()
    }

    pub fn is_picker_panel_open(&self) -> bool {
        self.ui().panel.is_open()
    }

    fn picker(&self) -> &Picker {
        &self.ui().picker
    }

    pub fn session_menu(&self) -> Vec<Item> {
        let item = |item: &NSMenuItem| Item {
            title: item.title().to_string(),
            enabled: item.isEnabled(),
            on: item.state() == NSControlStateValueOn,
        };
        self.ui().menu.session_items().iter().map(|entry| item(entry)).collect()
    }

    /// Lets the main thread do what the others asked of it until `done`.
    pub fn until(&self, what: &str, done: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < deadline, "never: {what}");
            self.settle();
        }
    }

    pub fn settle(&self) {
        NSRunLoop::mainRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
    }

    /// All text in the window that can be seen, one piece a line.
    pub fn text(&self) -> String {
        text_of(&self.ui().window)
    }

    /// The same of the picker's own window; nothing unless that is open.
    pub fn panel_text(&self) -> String {
        let panel = &self.ui().panel;
        if panel.is_open() {
            text_of(panel.window())
        } else {
            String::new()
        }
    }

    /// The status text in the title bar.
    pub fn status(&self) -> String {
        self.ui().status.stringValue().to_string()
    }

    pub fn resize(&self, width: f64, height: f64) {
        self.ui().window.setContentSize(NSSize::new(width, height));
    }

    /// The window with its title bar as a PNG.
    pub fn picture(&self) -> Option<Vec<u8>> {
        picture_of(&self.ui().window)
    }

    /// The same of the picker's own window.
    pub fn panel_picture(&self) -> Option<Vec<u8>> {
        picture_of(self.ui().panel.window())
    }
}

fn picture_of(window: &NSWindow) -> Option<Vec<u8>> {
    let content = window.contentView()?;
    // SAFETY: the view is in a window, which keeps its frame's view.
    let whole = unsafe { content.superview() }?;
    whole.layoutSubtreeIfNeeded();
    let picture = whole.bitmapImageRepForCachingDisplayInRect(whole.bounds())?;
    whole.cacheDisplayInRect_toBitmapImageRep(whole.bounds(), &picture);
    // SAFETY: no properties are passed, so none has a wrong type.
    let png = unsafe { picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
    png.map(|png| png.to_vec())
}

fn text_of(window: &NSWindow) -> String {
    let mut lines = Vec::new();
    if let Some(content) = window.contentView() {
        collect_text(&content, &mut lines);
    }
    lines.join("\n")
}

fn collect_text(view: &NSView, lines: &mut Vec<String>) {
    if view.isHidden() {
        return;
    }
    for action in [objc2::sel!(stringValue), objc2::sel!(title)] {
        if view.respondsToSelector(action) {
            // SAFETY: both return a string and take nothing.
            let text: Option<Retained<NSString>> = unsafe { msg_send![view, performSelector: action] };
            lines.extend(text.map(|text| text.to_string()).filter(|text| !text.is_empty()));
        }
    }
    view.subviews().iter().for_each(|part| collect_text(&part, lines));
}
