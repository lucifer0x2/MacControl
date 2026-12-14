//! The clipboard button in the title bar. It is a menu to click because the
//! keyboard belongs to the host while the video is shown.

use super::Delegate;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenuItem, NSPopUpButton};
use objc2_foundation::{ns_string, NSRect, NSString};

pub(super) const WIDTH: f64 = 52.0;

pub(super) struct ClipboardMenu {
    pub button: Retained<NSPopUpButton>,
    automatic: Retained<NSMenuItem>,
}

impl ClipboardMenu {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, frame: NSRect) -> ClipboardMenu {
        let button = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), frame, true);
        button.setAutoenablesItems(false);
        let name = ns_string!("Clipboard");
        button.setToolTip(Some(name));
        let add = |title: &NSString, action: Option<Sel>| {
            // SAFETY: the delegate implements every action given here.
            let item = unsafe {
                let key = ns_string!("");
                NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), title, action, key)
            };
            if let Some(menu) = button.menu() {
                menu.addItem(&item);
            }
            // SAFETY: the delegate outlives the menu.
            unsafe { item.setTarget(Some(delegate)) };
            item
        };
        // The first item of a pull-down is what the button itself shows.
        match NSImage::imageWithSystemSymbolName_accessibilityDescription(ns_string!("doc.on.clipboard"), Some(name)) {
            Some(image) => add(ns_string!(""), None).setImage(Some(&image)),
            None => drop(add(name, None)),
        }
        add(ns_string!("Send Clipboard to Host"), Some(sel!(sendClipboard:)));
        add(ns_string!("Get Clipboard from Host"), Some(sel!(fetchClipboard:)));
        if let Some(menu) = button.menu() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        let automatic = add(ns_string!("Sync Automatically"), Some(sel!(clipboardSyncSwitched:)));
        let this = ClipboardMenu { button, automatic };
        this.set_usable(false);
        this
    }

    /// Without a host that knows about the clipboard there is nothing to do.
    pub fn set_usable(&self, usable: bool) {
        self.button.setEnabled(usable);
    }

    pub fn set_automatic(&self, on: bool) {
        self.automatic.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    }
}
