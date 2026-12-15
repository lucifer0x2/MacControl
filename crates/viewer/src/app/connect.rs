//! What the window shows while it is not connected: a field for the host's
//! address, with the hosts used before, whether to show its desktop, and why
//! the last attempt failed; below it the switch for controlling this Mac (see
//! `host_switch`).

use super::host_switch::{self, HostSwitch};
use super::panel::{centred, heading, rect, small_text};
use super::Delegate;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSComboBox, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSSwitch,
    NSTextField, NSView,
};
use objc2_foundation::{ns_string, NSRect, NSSize, NSString};

const CONNECT_HEIGHT: f64 = 258.0;
/// Room between the part about other Macs and the one about this Mac.
const GAP: f64 = 20.0;
const PANEL: NSSize = NSSize { width: 420.0, height: CONNECT_HEIGHT + GAP + host_switch::HEIGHT };
/// The smallest content that holds the form.
pub(super) const SMALLEST: NSSize = NSSize { width: 480.0, height: PANEL.height + 24.0 };
const BUTTON_WIDTH: f64 = 110.0;
const HINT: &str = "The other Mac has to allow being controlled, with the switch below in its own MacControl, \
                    and has to accept this Mac's ssh key: no password is asked for.";
const DESKTOP_HINT: &str = "Turn it off to pick single windows of the other Mac instead.";
const ONLY_DESKTOP: &str = "The other Mac's MacControl is older and can only show its whole desktop. Update it there, \
                            or connect with Remote Desktop on.";

pub(super) struct ConnectForm {
    pub view: Retained<NSView>,
    pub field: Retained<NSComboBox>,
    pub host: HostSwitch,
    desktop: Retained<NSSwitch>,
    error: Retained<NSTextField>,
    /// The way out when the host can do nothing else.
    with_desktop: Retained<NSButton>,
}

impl ConnectForm {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, recent: &[String]) -> ConnectForm {
        let (view, panel) = centred(mtm, PANEL);
        let at = |x: f64, y: f64, width: f64, height: f64| -> NSRect {
            rect(x, y + GAP + host_switch::HEIGHT, width, height)
        };

        let title = heading(mtm, "Connect to a Mac");
        title.setFrame(at(0.0, 222.0, PANEL.width, 24.0));
        panel.addSubview(&title);

        let field =
            NSComboBox::initWithFrame(NSComboBox::alloc(mtm), at(0.0, 178.0, PANEL.width - BUTTON_WIDTH - 10.0, 26.0));
        field.setPlaceholderString(Some(ns_string!("user@host")));
        field.setCompletes(true);
        field.setNumberOfVisibleItems(8);
        panel.addSubview(&field);

        // SAFETY: the delegate implements both selectors and outlives the buttons.
        let (button, with_desktop) = unsafe {
            let button =
                |title, action| NSButton::buttonWithTitle_target_action(title, Some(delegate), Some(action), mtm);
            let with_desktop = ns_string!("Connect with Remote Desktop");
            (button(ns_string!("Connect"), sel!(connectClicked:)), button(with_desktop, sel!(connectWithDesktop:)))
        };
        button.setFrame(at(PANEL.width - BUTTON_WIDTH, 175.0, BUTTON_WIDTH, 32.0));
        // Return connects, also while the field is being edited.
        button.setKeyEquivalent(ns_string!("\r"));
        panel.addSubview(&button);

        let error = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        error.setTextColor(Some(&NSColor::systemRedColor()));
        error.setFrame(at(0.0, 122.0, PANEL.width, 46.0));
        panel.addSubview(&error);

        let desktop = NSSwitch::new(mtm);
        let size = desktop.intrinsicContentSize();
        desktop.setFrame(at(PANEL.width - size.width, 96.0 - size.height / 2.0, size.width, size.height));
        desktop.setAccessibilityLabel(Some(ns_string!("Remote Desktop")));
        // SAFETY: the delegate implements the selector and outlives the switch.
        unsafe {
            desktop.setTarget(Some(delegate));
            desktop.setAction(Some(sel!(desktopSwitched:)));
        }
        panel.addSubview(&desktop);
        let desktop_title = NSTextField::labelWithString(ns_string!("Remote Desktop"), mtm);
        desktop_title.setFont(Some(&NSFont::boldSystemFontOfSize(NSFont::systemFontSize())));
        desktop_title.setFrame(at(0.0, 94.0, 180.0, 20.0));
        panel.addSubview(&desktop_title);
        let desktop_hint = small_text(mtm, DESKTOP_HINT);
        desktop_hint.setFrame(at(0.0, 74.0, PANEL.width - size.width - 10.0, 18.0));
        panel.addSubview(&desktop_hint);
        with_desktop.setFrame(at(PANEL.width - size.width - 10.0 - 210.0, 91.0, 210.0, 28.0));
        with_desktop.setHidden(true);
        panel.addSubview(&with_desktop);

        let hint = small_text(mtm, HINT);
        hint.setFrame(at(0.0, 0.0, PANEL.width, 56.0));
        panel.addSubview(&hint);

        let host = HostSwitch::new(mtm, delegate, &panel, PANEL.width);
        let form = ConnectForm { view, field, host, desktop, error, with_desktop };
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
        self.with_desktop.setHidden(true);
    }

    /// The host has no views, and the user wants no desktop. Connecting with it
    /// all the same is for them to say.
    pub fn offer_desktop(&self) {
        self.show_error(ONLY_DESKTOP);
        self.with_desktop.setHidden(false);
    }

    /// Where the user has put the switch.
    pub fn desktop_wanted(&self) -> bool {
        self.desktop.state() == NSControlStateValueOn
    }

    pub fn set_desktop(&self, on: bool) {
        self.desktop.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    pub fn set_recent(&self, recent: &[String]) {
        self.field.removeAllItems();
        for host in recent {
            // SAFETY: an NSString is a valid object value for a combo box.
            unsafe { self.field.addItemWithObjectValue(&NSString::from_str(host)) };
        }
    }
}
