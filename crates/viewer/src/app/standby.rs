//! What the window shows while the session is paused: that it is, whether the
//! host is locked, and the way back. The video's view is out of the window
//! meanwhile, so neither keys nor pointer get to it.

use super::Delegate;
use crate::net::Standby;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSButton, NSColor,
    NSFont, NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{ns_string, NSPoint, NSRect, NSSize, NSString};

const PANEL: NSSize = NSSize { width: 420.0, height: 150.0 };
const BUTTON: NSSize = NSSize { width: 120.0, height: 32.0 };

pub(super) struct StandbyView {
    pub view: Retained<NSView>,
    title: Retained<NSTextField>,
    detail: Retained<NSTextField>,
    resume: Retained<NSButton>,
}

impl StandbyView {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate) -> StandbyView {
        let at = |x: f64, y: f64, width: f64, height: f64| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        let whole = at(0.0, 0.0, PANEL.width, PANEL.height);
        let view = NSView::initWithFrame(NSView::alloc(mtm), whole);
        // The window is black, so the dark look keeps the text readable.
        // SAFETY: reading a constant.
        if let Some(dark) = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }) {
            view.setAppearance(Some(&dark));
        }
        // A panel of fixed size that stays in the middle of the window.
        let panel = NSView::initWithFrame(NSView::alloc(mtm), whole);
        panel.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        view.addSubview(&panel);

        let title = NSTextField::labelWithString(ns_string!(""), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
        title.setAlignment(NSTextAlignment::Center);
        title.setFrame(at(0.0, 122.0, PANEL.width, 24.0));
        panel.addSubview(&title);

        let detail = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        detail.setAlignment(NSTextAlignment::Center);
        detail.setFrame(at(0.0, 52.0, PANEL.width, 60.0));
        panel.addSubview(&detail);

        // SAFETY: the delegate implements both selectors and outlives the buttons.
        let (resume, disconnect) = unsafe {
            let button =
                |title, action| NSButton::buttonWithTitle_target_action(title, Some(delegate), Some(action), mtm);
            (button(ns_string!("Resume"), sel!(resumeSession:)), button(ns_string!("Disconnect"), sel!(disconnect:)))
        };
        let middle = PANEL.width / 2.0;
        disconnect.setFrame(at(middle - BUTTON.width - 5.0, 4.0, BUTTON.width, BUTTON.height));
        resume.setFrame(at(middle + 5.0, 4.0, BUTTON.width, BUTTON.height));
        resume.setKeyEquivalent(ns_string!("\r"));
        panel.addSubview(&disconnect);
        panel.addSubview(&resume);
        StandbyView { view, title, detail, resume }
    }

    pub fn show(&self, standby: Standby) {
        let Text { title, detail, warning } = describe(standby);
        self.title.setStringValue(&NSString::from_str(title));
        self.detail.setStringValue(&NSString::from_str(detail));
        let colour = if warning { NSColor::systemOrangeColor() } else { NSColor::secondaryLabelColor() };
        self.detail.setTextColor(Some(&colour));
        self.resume.setEnabled(!matches!(standby, Standby::Resuming { .. }));
    }
}

pub(super) struct Text {
    /// Also the status text in the title bar.
    pub title: &'static str,
    detail: &'static str,
    /// The user has to know before they walk away.
    warning: bool,
}

pub(super) fn describe(standby: Standby) -> Text {
    let (title, detail, warning) = match standby {
        Standby::Off => ("", "", false),
        Standby::Pausing => ("Pausing…", "Waiting for the host.", false),
        Standby::Resuming { lock_failed: false } => {
            ("Resuming…", "The host wakes its display and starts the video.", false)
        }
        Standby::Resuming { lock_failed: true } => {
            ("Resuming…", "The host could not lock its screen. It wakes its display and starts the video.", true)
        }
        Standby::On { locked: true, .. } => {
            ("Paused · host locked", "The connection stays open. Both displays may go to sleep.", false)
        }
        Standby::On { lock_failed: true, .. } => (
            "Paused · host NOT locked",
            "The host could not lock its screen. Whoever is at that Mac can use it. Resume and lock it from its \
             Apple menu.",
            true,
        ),
        Standby::On { .. } => (
            "Paused · host not locked",
            "The connection stays open. Both displays may go to sleep. Whoever is at the host can use it.",
            false,
        ),
    };
    Text { title, detail, warning }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_screen_known_to_be_locked_is_called_locked() {
        let on = |locked, lock_failed| describe(Standby::On { locked, lock_failed });
        assert_eq!(on(true, false).title, "Paused · host locked");
        assert!(!on(true, false).warning);
        assert!(on(false, true).warning, "the user asked for it and walks away");
        assert!(on(false, true).title.contains("NOT locked"));
        assert!(on(false, false).title.contains("not locked") && !on(false, false).warning);
        let resuming = |lock_failed| Standby::Resuming { lock_failed };
        for unknown in [Standby::Pausing, resuming(false), resuming(true)] {
            assert!(!describe(unknown).title.contains("locked"));
        }
        assert!(describe(resuming(true)).warning && !describe(resuming(false)).warning);
    }
}
