//! The part of the form that is about this Mac: a switch that lets others
//! control it, and what the host says about that.

use super::Delegate;
use crate::this_mac::{Access, Report};
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSSwitch,
    NSTextField, NSView,
};
use objc2_foundation::{ns_string, NSPoint, NSRect, NSSize, NSString};

pub(super) const HEIGHT: f64 = 108.0;

pub(super) struct HostSwitch {
    switch: Retained<NSSwitch>,
    detail: Retained<NSTextField>,
}

impl HostSwitch {
    /// Fills the lowest `HEIGHT` points of `panel`.
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, panel: &NSView, width: f64) -> HostSwitch {
        let at = |x: f64, y: f64, width: f64, height: f64| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
        let line = NSBox::initWithFrame(NSBox::alloc(mtm), at(0.0, HEIGHT - 1.0, width, 1.0));
        line.setBoxType(NSBoxType::Separator);
        panel.addSubview(&line);

        // Its size is the system's and differs between versions of macOS.
        let switch = NSSwitch::new(mtm);
        let size = switch.intrinsicContentSize();

        let title = NSTextField::labelWithString(ns_string!("Allow this Mac to be controlled"), mtm);
        title.setFont(Some(&NSFont::boldSystemFontOfSize(NSFont::systemFontSize())));
        title.setFrame(at(0.0, HEIGHT - 42.0, width - size.width - 10.0, 20.0));
        panel.addSubview(&title);

        switch.setFrame(at(width - size.width, HEIGHT - 32.0 - size.height / 2.0, size.width, size.height));
        switch.setAccessibilityLabel(Some(ns_string!("Allow this Mac to be controlled")));
        // SAFETY: the delegate implements the selector and outlives the switch.
        unsafe {
            switch.setTarget(Some(delegate));
            switch.setAction(Some(sel!(hostSwitched:)));
        }
        panel.addSubview(&switch);

        let detail = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        detail.setFont(Some(&NSFont::systemFontOfSize(NSFont::smallSystemFontSize())));
        detail.setFrame(at(0.0, 0.0, width, HEIGHT - 50.0));
        panel.addSubview(&detail);

        let this = HostSwitch { switch, detail };
        this.busy("Checking…");
        this
    }

    /// Where the user has put the switch.
    pub fn wanted(&self) -> bool {
        self.switch.state() == NSControlStateValueOn
    }

    /// Nothing can be switched until `show` or `show_problem`.
    pub fn busy(&self, why: &str) {
        self.switch.setEnabled(false);
        self.say(why, false);
    }

    pub fn show(&self, access: &Access) {
        self.switch.setEnabled(*access != Access::NoHost);
        // On for a leftover host, so that it can be turned off. Off when nobody
        // knows: turning on is what replaces a host that does not work.
        let on = matches!(access, Access::On(_) | Access::Silent | Access::Leftover);
        self.switch.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        let (text, warning) = describe(access);
        self.say(&text, warning);
    }

    pub fn show_problem(&self, access: &Access, problem: &str) {
        self.show(access);
        self.say(problem, true);
    }

    fn say(&self, text: &str, warning: bool) {
        let colour = if warning { NSColor::systemOrangeColor() } else { NSColor::secondaryLabelColor() };
        self.detail.setTextColor(Some(&colour));
        self.detail.setStringValue(&NSString::from_str(text));
    }
}

/// What to say, and whether the user has to do something about it.
fn describe(access: &Access) -> (String, bool) {
    let Report { screen_recording, accessibility, viewer, outdated } = match access {
        Access::NoHost => return ("MacRemoteHost.app is not in the Applications folder of your home.".into(), false),
        Access::Off => return ("Off. Nobody can connect to this Mac.".into(), false),
        Access::Leftover => {
            let text = "Switched off, but a host still runs and others can connect. Turn this off to stop it.";
            return (text.into(), true);
        }
        Access::Unknown(reason) => {
            return (format!("Cannot tell whether others can connect to this Mac: {reason}"), true);
        }
        Access::Silent => return ("On, but the host has not reported yet.".into(), false),
        Access::On(report) => report,
    };
    let missing = match (screen_recording, accessibility) {
        (true, true) => None,
        (false, true) => Some("Screen Recording"),
        (true, false) => Some("Accessibility"),
        (false, false) => Some("Screen Recording and Accessibility"),
    };
    if let Some(missing) = missing {
        let text = format!(
            "On, but not allowed {missing} yet. Allow MacRemote Host in System Settings > Privacy & Security, \
             then turn this off and on again."
        );
        return (text, true);
    }
    let state = match viewer {
        Some(viewer) => format!("On. Connected: {viewer}."),
        None => "On, also after the next login. Nobody is connected.".to_string(),
    };
    match outdated {
        true => (format!("{state} This app brings another version of the host: turn this off and on to use it."), true),
        false => (state, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_missing_is_named_before_anything_else() {
        let on = |report| describe(&Access::On(report));
        let good = Report { screen_recording: true, accessibility: true, ..Report::default() };
        assert_eq!(on(good.clone()), ("On, also after the next login. Nobody is connected.".into(), false));
        let (text, warning) = on(Report { viewer: Some("203.0.113.7:6 since 08:12:03Z".into()), ..good.clone() });
        assert!(text.contains("203.0.113.7") && !warning);
        let (text, warning) = on(Report { outdated: true, ..good.clone() });
        assert!(text.contains("off and on") && warning);
        let (text, warning) = on(Report { accessibility: false, outdated: true, ..good });
        assert!(text.contains("not allowed Accessibility yet") && warning);
        assert!(on(Report::default()).0.contains("Screen Recording and Accessibility"));
        assert!(!describe(&Access::Off).1);
    }

    #[test]
    fn only_a_host_known_to_be_off_is_called_safe() {
        assert!(describe(&Access::Off).0.contains("Nobody can connect"));
        for access in [Access::Leftover, Access::Unknown("Permission denied".into())] {
            let (text, warning) = describe(&access);
            assert!(!text.contains("Nobody") && warning, "{text}");
        }
    }
}
