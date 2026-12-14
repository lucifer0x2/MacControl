//! A button in the title bar with a menu below it. A menu to click, because the
//! keyboard belongs to the host while the video is shown.

use super::Delegate;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSImage, NSMenuItem, NSPopUpButton};
use objc2_foundation::{ns_string, NSRect, NSString};

pub(super) const WIDTH: f64 = 52.0;

pub(super) struct PullDown<'a> {
    pub button: Retained<NSPopUpButton>,
    delegate: &'a Delegate,
    mtm: MainThreadMarker,
}

impl<'a> PullDown<'a> {
    /// Shows the system symbol `symbol`, or `name` where macOS does not have it.
    pub fn new(
        mtm: MainThreadMarker,
        delegate: &'a Delegate,
        frame: NSRect,
        symbol: &NSString,
        name: &NSString,
    ) -> PullDown<'a> {
        let button = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), frame, true);
        button.setAutoenablesItems(false);
        button.setToolTip(Some(name));
        let this = PullDown { button, delegate, mtm };
        // The first item of a pull-down is what the button itself shows.
        match NSImage::imageWithSystemSymbolName_accessibilityDescription(symbol, Some(name)) {
            Some(image) => this.add(ns_string!(""), None).setImage(Some(&image)),
            None => drop(this.add(name, None)),
        }
        this
    }

    /// `action` has to be one that the delegate implements.
    pub fn add(&self, title: &NSString, action: Option<Sel>) -> Retained<NSMenuItem> {
        // SAFETY: the delegate implements every action given here.
        let item = unsafe {
            let key = ns_string!("");
            NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(self.mtm), title, action, key)
        };
        if let Some(menu) = self.button.menu() {
            menu.addItem(&item);
        }
        // SAFETY: the delegate outlives the menu.
        unsafe { item.setTarget(Some(self.delegate)) };
        item
    }

    pub fn add_separator(&self) {
        if let Some(menu) = self.button.menu() {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        }
    }
}
