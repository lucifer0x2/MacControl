//! The button in the title bar for leaving the host for a while, or for good.

use super::pull_down::PullDown;
use super::Delegate;
use crate::net::Standby;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::{NSMenuItem, NSPopUpButton};
use objc2_foundation::{ns_string, NSRect};

pub(super) struct SessionMenu {
    pub button: Retained<NSPopUpButton>,
    pause: [Retained<NSMenuItem>; 2],
    resume: Retained<NSMenuItem>,
}

impl SessionMenu {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, frame: NSRect) -> SessionMenu {
        let menu = PullDown::new(mtm, delegate, frame, ns_string!("pause.circle"), ns_string!("Session"));
        let pause = [
            menu.add(ns_string!("Pause and Lock Host"), Some(sel!(pauseAndLock:))),
            menu.add(ns_string!("Pause"), Some(sel!(pauseSession:))),
        ];
        let resume = menu.add(ns_string!("Resume"), Some(sel!(resumeSession:)));
        menu.add_separator();
        menu.add(ns_string!("Disconnect"), Some(sel!(disconnect:)));
        let this = SessionMenu { button: menu.button, pause, resume };
        this.button.setEnabled(false);
        this
    }

    /// `host` is whether one was chosen, `can_pause` whether it is connected and
    /// knows how to.
    pub fn show(&self, host: bool, can_pause: bool, standby: Standby) {
        self.button.setEnabled(host);
        for item in &self.pause {
            item.setEnabled(can_pause && standby == Standby::Off);
            let why_not = ns_string!("Needs a connected host whose MacControl can pause as well");
            item.setToolTip((!can_pause).then_some(why_not));
        }
        self.resume.setEnabled(matches!(standby, Standby::Pausing | Standby::On { .. }));
    }
}
