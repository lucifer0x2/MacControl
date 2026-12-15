//! The main window while Desktop is off: that it is, the switch back, and below
//! that the picker; or, while the host is locked, how to unlock it. Desktop is
//! only ever switched on by a click here, never by itself.

use super::panel::{centred, dark_view, heading, rect, small_text};
use super::Delegate;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSButton, NSColor, NSTextAlignment, NSTextField, NSView};
use objc2_foundation::{ns_string, NSSize, NSString};

const SIZE: NSSize = NSSize { width: 560.0, height: 460.0 };
const STRIP_HEIGHT: f64 = 64.0;
const BUTTON_WIDTH: f64 = 190.0;

pub(super) struct WithoutDesktop {
    pub view: Retained<NSView>,
    /// Where the picker goes.
    pub area: Retained<NSView>,
}

impl WithoutDesktop {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate) -> WithoutDesktop {
        let view = dark_view(mtm, SIZE);
        let width = NSAutoresizingMaskOptions::ViewWidthSizable;
        let below = SIZE.height - STRIP_HEIGHT;

        let title = heading(mtm, "Remote Desktop is off");
        title.setFrame(rect(16.0, below + 28.0, SIZE.width - BUTTON_WIDTH - 40.0, 24.0));
        let detail = small_text(mtm, "Nothing of the other Mac's desktop is sent.");
        detail.setFrame(rect(16.0, below + 8.0, SIZE.width - BUTTON_WIDTH - 40.0, 18.0));
        let button = turn_on(mtm, delegate, ns_string!("Turn On Remote Desktop"));
        button.setFrame(rect(SIZE.width - BUTTON_WIDTH - 12.0, below + 16.0, BUTTON_WIDTH, 32.0));
        for (part, mask) in [(&**title, width), (&**detail, width)] {
            part.setAutoresizingMask(mask | NSAutoresizingMaskOptions::ViewMinYMargin);
            view.addSubview(part);
        }
        button
            .setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMinYMargin);
        view.addSubview(&button);

        let area = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, SIZE.width, below));
        area.setAutoresizingMask(width | NSAutoresizingMaskOptions::ViewHeightSizable);
        view.addSubview(&area);
        WithoutDesktop { view, area }
    }
}

const PANEL: NSSize = NSSize { width: 420.0, height: 150.0 };

pub(super) struct LockedView {
    pub view: Retained<NSView>,
    detail: Retained<NSTextField>,
}

impl LockedView {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate) -> LockedView {
        let (view, panel) = centred(mtm, PANEL);
        let title = heading(mtm, "The other Mac is locked");
        title.setAlignment(NSTextAlignment::Center);
        title.setFrame(rect(0.0, 122.0, PANEL.width, 24.0));
        panel.addSubview(&title);
        let detail = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        detail.setAlignment(NSTextAlignment::Center);
        detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
        detail.setFrame(rect(0.0, 44.0, PANEL.width, 68.0));
        panel.addSubview(&detail);
        let button = turn_on(mtm, delegate, ns_string!("Turn On Remote Desktop to Unlock"));
        button.setFrame(rect((PANEL.width - 260.0) / 2.0, 4.0, 260.0, 32.0));
        panel.addSubview(&button);
        LockedView { view, detail }
    }

    /// `windows` is how many remote windows wait for the host to be unlocked.
    pub fn show(&self, windows: usize) {
        self.detail.setStringValue(&NSString::from_str(describe(windows)));
    }
}

fn describe(windows: usize) -> &'static str {
    match windows {
        0 => "Its windows cannot be listed or shown until somebody unlocks it. Remote Desktop shows the lock screen.",
        _ => {
            "The remote window comes back once somebody unlocks it. Remote Desktop shows the lock screen, and can be \
             turned off again after that."
        }
    }
}

fn turn_on(mtm: MainThreadMarker, delegate: &Delegate, title: &NSString) -> Retained<NSButton> {
    // SAFETY: the delegate implements the selector and outlives the button.
    unsafe { NSButton::buttonWithTitle_target_action(title, Some(delegate), Some(sel!(turnOnDesktop:)), mtm) }
}
