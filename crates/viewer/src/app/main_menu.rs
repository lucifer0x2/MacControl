//! The menu bar. All that can be done with the session is here too, so that it
//! stays in reach while no window of this app is open.

use super::chrome::NAME;
use super::session_menu::{allow, SessionItems};
use super::situation::Offer;
use super::Delegate;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuItem};
use objc2_foundation::{ns_string, NSString};

pub(super) struct MainMenu {
    pub menu: Retained<NSMenu>,
    session: SessionItems,
    clipboard: [Retained<NSMenuItem>; 3],
}

impl MainMenu {
    /// None of the items has a shortcut, apart from those for the text fields:
    /// Cmd-Q and the like belong to the host. While the video has the keyboard,
    /// all Command keys go to the host, those of the Edit menu too.
    pub fn new(mtm: MainThreadMarker, delegate: &Delegate) -> MainMenu {
        let item = |title: &str, action: Sel, key: &NSString| {
            let title = NSString::from_str(title);
            // SAFETY: every action is implemented by the delegate or by the
            // responder chain's text views and NSApplication.
            unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &title, Some(action), key) }
        };
        let ours = |title: &str, action: Sel| {
            let item = item(title, action, ns_string!(""));
            // SAFETY: the delegate implements the action and lives as long as the menu.
            unsafe { item.setTarget(Some(delegate)) };
            item
        };
        let separator = || NSMenuItem::separatorItem(mtm);
        let menu = NSMenu::new(mtm);
        let submenu = |title: &str, items: &[&NSMenuItem]| {
            let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
            items.iter().for_each(|item| submenu.addItem(item));
            let holder = NSMenuItem::new(mtm);
            holder.setSubmenu(Some(&submenu));
            menu.addItem(&holder);
            submenu
        };

        let session = SessionItems {
            open_window: ours("Open Remote Window…", sel!(openRemoteWindow:)),
            desktop: ours("Remote Desktop", sel!(toggleDesktop:)),
            pause: [ours("Pause and Lock Host", sel!(pauseAndLock:)), ours("Pause", sel!(pauseSession:))],
            resume: ours("Resume", sel!(resumeSession:)),
            disconnect: ours("Disconnect", sel!(disconnect:)),
        };
        let clipboard = [
            ours("Send Clipboard to Host", sel!(sendClipboard:)),
            ours("Get Clipboard from Host", sel!(fetchClipboard:)),
            ours("Sync Clipboard Automatically", sel!(clipboardSyncSwitched:)),
        ];
        submenu(NAME, &[&item(&format!("Quit {NAME}"), sel!(terminate:), ns_string!(""))]);
        submenu(
            "Edit",
            &[
                &item("Cut", sel!(cut:), ns_string!("x")),
                &item("Copy", sel!(copy:), ns_string!("c")),
                &item("Paste", sel!(paste:), ns_string!("v")),
                &item("Select All", sel!(selectAll:), ns_string!("a")),
            ],
        );
        let SessionItems { open_window, desktop, pause, resume, disconnect } = &session;
        let [send, fetch, sync] = &clipboard;
        let (first, second, third) = (separator(), separator(), separator());
        let items: [&NSMenuItem; 12] = [
            open_window,
            desktop,
            &first,
            send,
            fetch,
            sync,
            &second,
            &pause[0],
            &pause[1],
            resume,
            &third,
            disconnect,
        ];
        // Its items are switched on and off with those in the title bar.
        submenu("Session", &items).setAutoenablesItems(false);
        MainMenu { menu, session, clipboard }
    }

    pub fn show(&self, offer: &Offer) {
        self.session.show(offer);
        self.clipboard.iter().for_each(|item| allow(item, offer.clipboard));
    }

    /// In the order they have in the menu.
    pub fn session_items(&self) -> [&NSMenuItem; 9] {
        let SessionItems { open_window, desktop, pause, resume, disconnect } = &self.session;
        let [send, fetch, sync] = &self.clipboard;
        [open_window, desktop, send, fetch, sync, &pause[0], &pause[1], resume, disconnect]
    }

    pub fn set_clipboard_automatic(&self, on: bool) {
        self.clipboard[2].setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    }
}
