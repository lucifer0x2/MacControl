//! The button in the title bar for what the session shows, and for leaving the
//! host for a while or for good.

use super::pull_down::PullDown;
use super::situation::{Offer, Usable};
use super::Delegate;
use objc2::rc::Retained;
use objc2::{sel, MainThreadMarker};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSMenuItem, NSPopUpButton};
use objc2_foundation::{ns_string, NSRect, NSString};

pub(super) struct SessionMenu {
    pub button: Retained<NSPopUpButton>,
    items: SessionItems,
}

/// What the session can be told to do. The main menu has the same items.
pub(super) struct SessionItems {
    pub open_window: Retained<NSMenuItem>,
    pub desktop: Retained<NSMenuItem>,
    pub pause: [Retained<NSMenuItem>; 2],
    pub resume: Retained<NSMenuItem>,
    pub disconnect: Retained<NSMenuItem>,
}

impl SessionMenu {
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate, frame: NSRect) -> SessionMenu {
        let menu = PullDown::new(mtm, delegate, frame, ns_string!("pause.circle"), ns_string!("Session"));
        let open_window = menu.add(ns_string!("Open Remote Window…"), Some(sel!(openRemoteWindow:)));
        let desktop = menu.add(ns_string!("Remote Desktop"), Some(sel!(toggleDesktop:)));
        menu.add_separator();
        let pause = [
            menu.add(ns_string!("Pause and Lock Host"), Some(sel!(pauseAndLock:))),
            menu.add(ns_string!("Pause"), Some(sel!(pauseSession:))),
        ];
        let resume = menu.add(ns_string!("Resume"), Some(sel!(resumeSession:)));
        menu.add_separator();
        let disconnect = menu.add(ns_string!("Disconnect"), Some(sel!(disconnect:)));
        let items = SessionItems { open_window, desktop, pause, resume, disconnect };
        let this = SessionMenu { button: menu.button, items };
        this.button.setEnabled(false);
        this
    }

    pub fn show(&self, offer: &Offer) {
        self.button.setEnabled(offer.disconnect);
        self.items.show(offer);
    }
}

impl SessionItems {
    pub fn show(&self, offer: &Offer) {
        allow(&self.open_window, offer.open_window);
        allow(&self.desktop, offer.switch_desktop);
        self.desktop.setState(if offer.desktop { NSControlStateValueOn } else { NSControlStateValueOff });
        self.pause.iter().for_each(|item| allow(item, offer.pause));
        self.resume.setEnabled(offer.resume);
        self.disconnect.setEnabled(offer.disconnect);
    }
}

/// An item that cannot be used says why.
pub(super) fn allow(item: &NSMenuItem, usable: Usable) {
    item.setEnabled(usable.is_ok());
    item.setToolTip(usable.err().map(NSString::from_str).as_deref());
}
