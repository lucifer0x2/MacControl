//! The clipboard button in the title bar.

use super::pull_down::PullDown;
use super::Delegate;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSMenuItem, NSPopUpButton};
use objc2_foundation::{ns_string, NSRect};

pub(super) struct ClipboardMenu {
    pub button: Retained<NSPopUpButton>,
    automatic: Retained<NSMenuItem>,
}

impl ClipboardMenu {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, frame: NSRect) -> ClipboardMenu {
        let menu = PullDown::new(mtm, delegate, frame, ns_string!("doc.on.clipboard"), ns_string!("Clipboard"));
        menu.add(ns_string!("Send Clipboard to Host"), Some(sel!(sendClipboard:)));
        menu.add(ns_string!("Get Clipboard from Host"), Some(sel!(fetchClipboard:)));
        menu.add_separator();
        let automatic = menu.add(ns_string!("Sync Automatically"), Some(sel!(clipboardSyncSwitched:)));
        let this = ClipboardMenu { button: menu.button, automatic };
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
