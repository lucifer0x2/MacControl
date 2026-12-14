//! What the window shows while it is not connected: a field for the host's
//! address, with the hosts used before, and why the last attempt failed;
//! below it the switch for controlling this Mac (see `host_switch`).

use super::host_switch::{self, HostSwitch};
use super::Delegate;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSButton, NSColor,
    NSComboBox, NSFont, NSTextField, NSView,
};
use objc2_foundation::{ns_string, NSPoint, NSRect, NSSize, NSString};

const CONNECT_HEIGHT: f64 = 200.0;
/// Room between the part about other Macs and the one about this Mac.
const GAP: f64 = 20.0;
const PANEL: NSSize = NSSize { width: 420.0, height: CONNECT_HEIGHT + GAP + host_switch::HEIGHT };
const BUTTON_WIDTH: f64 = 110.0;
const HINT: &str = "The other Mac has to allow being controlled, with the switch below in its own MacControl, \
                    and has to accept this Mac's ssh key: no password is asked for.";

pub(super) struct ConnectForm {
    pub view: Retained<NSView>,
    pub field: Retained<NSComboBox>,
    pub host: HostSwitch,
    error: Retained<NSTextField>,
}

impl ConnectForm {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, recent: &[String]) -> ConnectForm {
        let view = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), PANEL));
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        // The window is black, so the dark look keeps the text readable.
        // SAFETY: reading a constant.
        if let Some(dark) = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }) {
            view.setAppearance(Some(&dark));
        }
        // A panel of fixed size that stays in the middle of the window.
        let panel = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), PANEL));
        panel.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        view.addSubview(&panel);
        let at = |x: f64, y: f64, width: f64, height: f64| {
            NSRect::new(NSPoint::new(x, y + GAP + host_switch::HEIGHT), NSSize::new(width, height))
        };

        let title = NSTextField::labelWithString(ns_string!("Connect to a Mac"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
        title.setFrame(at(0.0, 164.0, PANEL.width, 24.0));
        panel.addSubview(&title);

        let field =
            NSComboBox::initWithFrame(NSComboBox::alloc(mtm), at(0.0, 120.0, PANEL.width - BUTTON_WIDTH - 10.0, 26.0));
        field.setPlaceholderString(Some(ns_string!("user@host")));
        field.setCompletes(true);
        field.setNumberOfVisibleItems(8);
        panel.addSubview(&field);

        // SAFETY: the delegate implements the selector and outlives the button.
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                ns_string!("Connect"),
                Some(delegate),
                Some(sel!(connectClicked:)),
                mtm,
            )
        };
        button.setFrame(at(PANEL.width - BUTTON_WIDTH, 117.0, BUTTON_WIDTH, 32.0));
        // Return connects, also while the field is being edited.
        button.setKeyEquivalent(ns_string!("\r"));
        panel.addSubview(&button);

        let error = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        error.setTextColor(Some(&NSColor::systemRedColor()));
        error.setFrame(at(0.0, 64.0, PANEL.width, 46.0));
        panel.addSubview(&error);

        let hint = NSTextField::wrappingLabelWithString(&NSString::from_str(HINT), mtm);
        hint.setFont(Some(&NSFont::systemFontOfSize(NSFont::smallSystemFontSize())));
        hint.setTextColor(Some(&NSColor::secondaryLabelColor()));
        hint.setFrame(at(0.0, 0.0, PANEL.width, 56.0));
        panel.addSubview(&hint);

        let host = HostSwitch::new(mtm, delegate, &panel, PANEL.width);
        let form = ConnectForm { view, field, host, error };
        form.set_recent(recent);
        if let Some(last) = recent.first() {
            form.field.setStringValue(&NSString::from_str(last));
        }
        form
    }

    /// What the user typed or picked.
    pub fn typed(&self) -> String {
        self.field.stringValue().to_string()
    }

    pub fn show_error(&self, error: &str) {
        self.error.setStringValue(&NSString::from_str(error));
    }

    pub fn set_recent(&self, recent: &[String]) {
        self.field.removeAllItems();
        for host in recent {
            // SAFETY: an NSString is a valid object value for a combo box.
            unsafe { self.field.addItemWithObjectValue(&NSString::from_str(host)) };
        }
    }
}
