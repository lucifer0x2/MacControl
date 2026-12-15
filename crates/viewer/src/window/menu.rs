//! The menu of a remote window's own app. Its shortcuts are this Mac's: they act
//! on the local window only, but for the one that closes the window on the other
//! Mac. ⌘` needs no item, AppKit offers it to every app.

use super::Identity;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{ns_string, NSString};

/// Also makes its Window menu the one that macOS lists the window in.
pub(super) fn main_menu(mtm: MainThreadMarker, identity: &Identity) -> Retained<NSMenu> {
    let item = |title: &str, action: Sel, key: &NSString| {
        let title = NSString::from_str(title);
        // SAFETY: NSApplication, its delegate or the window implement every action.
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &title, Some(action), key) }
    };
    let menu = NSMenu::new(mtm);
    let submenu = |title: &NSString, items: &[Retained<NSMenuItem>]| {
        let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), title);
        for item in items {
            submenu.addItem(item);
        }
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&submenu));
        menu.addItem(&holder);
        submenu
    };
    let name = identity.name();
    let others = item("Hide Others", sel!(hideOtherApplications:), ns_string!("h"));
    others.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    submenu(
        &NSString::from_str(&name),
        &[
            item(&format!("Hide {name}"), sel!(hide:), ns_string!("h")),
            others,
            item("Show All", sel!(unhideAllApplications:), ns_string!("")),
            NSMenuItem::separatorItem(mtm),
            item(&quit_title(identity), sel!(terminate:), ns_string!("q")),
        ],
    );
    submenu(
        ns_string!("File"),
        &[
            // The view takes the shortcut first; the item is there to say what it does.
            item(&format!("Close Window on {}", identity.host()), sel!(closeOnHost:), ns_string!("w")),
            item("Close This View Only", sel!(performClose:), ns_string!("")),
        ],
    );
    let window = submenu(
        ns_string!("Window"),
        &[
            item("Minimize", sel!(performMiniaturize:), ns_string!("m")),
            item("Zoom", sel!(performZoom:), ns_string!("")),
            NSMenuItem::separatorItem(mtm),
            item("Bring All to Front", sel!(arrangeInFront:), ns_string!("")),
        ],
    );
    NSApplication::sharedApplication(mtm).setWindowsMenu(Some(&window));
    menu
}

/// Quitting ends the view, not the app on the other Mac, and that is said.
fn quit_title(identity: &Identity) -> String {
    format!("Quit, Leaving {} Open on {}", identity.app(), identity.host())
}
