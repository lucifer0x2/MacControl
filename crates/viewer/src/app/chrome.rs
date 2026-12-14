//! The window's fixed furniture: the bar in the title bar and the menu.

use super::clipboard_menu::ClipboardMenu;
use super::session_menu::SessionMenu;
use super::{pull_down, Delegate};
use macremote_proto::MaxRes;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSFontWeightRegular, NSLayoutAttribute, NSMenu, NSMenuItem, NSPopUpButton,
    NSTextAlignment, NSTextField, NSTitlebarAccessoryViewController, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{ns_string, NSPoint, NSRect, NSSize, NSString};

/// What the user knows the app by. The programs, the bundle identifiers and the
/// host's app still carry the earlier name, MacRemote: macOS ties the host's
/// permissions to them, and viewers look for the host under it.
pub(super) const NAME: &str = "MacControl";

const BAR_SIZE: NSSize = NSSize { width: 676.0, height: 30.0 };
const POPUP_WIDTH: f64 = 110.0;

/// The window, empty. `frame` is that of its content.
pub(super) fn window(mtm: MainThreadMarker, frame: NSRect) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: standard window initialiser; the window is kept alive by `Ui`.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str(NAME));
    window.setBackgroundColor(Some(&NSColor::blackColor()));
    window.setContentMinSize(NSSize::new(480.0, 376.0));
    window
}

pub(super) struct TopBar {
    pub bar: Retained<NSTitlebarAccessoryViewController>,
    pub status: Retained<NSTextField>,
    pub popup: Retained<NSPopUpButton>,
    pub clipboard: ClipboardMenu,
    pub session: SessionMenu,
}

/// The bar at the right of the title bar: status text, then the session, the
/// clipboard and the maximum resolution.
pub(super) fn top_bar(mtm: MainThreadMarker, delegate: &Delegate) -> TopBar {
    let bar_view = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), BAR_SIZE));

    let status = NSTextField::labelWithString(ns_string!("Starting…"), mtm);
    let controls = 2.0 * (pull_down::WIDTH + 4.0) + POPUP_WIDTH + 8.0;
    status.setFrame(NSRect::new(NSPoint::new(0.0, 7.0), NSSize::new(BAR_SIZE.width - controls - 8.0, 16.0)));
    status.setAlignment(NSTextAlignment::Right);
    // SAFETY: reading a constant.
    status.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(NSFont::smallSystemFontSize(), unsafe {
        NSFontWeightRegular
    })));
    status.setTextColor(Some(&NSColor::secondaryLabelColor()));
    bar_view.addSubview(&status);

    let menu_at = |x: f64| NSRect::new(NSPoint::new(x, 2.0), NSSize::new(pull_down::WIDTH, 26.0));
    let session = SessionMenu::new(mtm, delegate, menu_at(BAR_SIZE.width - controls));
    bar_view.addSubview(&session.button);
    let clipboard = ClipboardMenu::new(mtm, delegate, menu_at(BAR_SIZE.width - controls + pull_down::WIDTH + 4.0));
    bar_view.addSubview(&clipboard.button);

    let popup_frame =
        NSRect::new(NSPoint::new(BAR_SIZE.width - POPUP_WIDTH - 8.0, 2.0), NSSize::new(POPUP_WIDTH, 26.0));
    let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), popup_frame, false);
    for cap in MaxRes::ALL {
        popup.addItemWithTitle(&NSString::from_str(cap.label()));
    }
    // SAFETY: the delegate implements the selector and outlives the control.
    unsafe {
        popup.setTarget(Some(delegate));
        popup.setAction(Some(sel!(maxResolutionChanged:)));
    }
    popup.setToolTip(Some(ns_string!("Maximum resolution")));
    bar_view.addSubview(&popup);

    let bar = NSTitlebarAccessoryViewController::new(mtm);
    bar.setView(&bar_view);
    bar.setLayoutAttribute(NSLayoutAttribute::Trailing);
    TopBar { bar, status, popup, clipboard, session }
}

/// The application menu, with Disconnect and Quit, and an Edit menu for the
/// address field. None of the application's items has a shortcut: Cmd-Q
/// belongs to the host. While the video has the keyboard, all Command keys go
/// to the host, those of the Edit menu too.
pub(super) fn main_menu(mtm: MainThreadMarker, delegate: &Delegate) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    let item = |title: &NSString, action: Sel, key: &NSString| {
        // SAFETY: every action is implemented by the delegate or by the
        // responder chain's text views and NSApplication.
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), title, Some(action), key) }
    };
    let submenu = |title: &NSString, items: &[Retained<NSMenuItem>]| {
        let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), title);
        for item in items {
            submenu.addItem(item);
        }
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&submenu));
        menu.addItem(&holder);
    };
    let disconnect = item(ns_string!("Disconnect"), sel!(disconnect:), ns_string!(""));
    // SAFETY: the delegate implements `disconnect:` and lives as long as the menu.
    unsafe { disconnect.setTarget(Some(delegate)) };
    let quit = item(&NSString::from_str(&format!("Quit {}", NAME)), sel!(terminate:), ns_string!(""));
    submenu(&NSString::from_str(NAME), &[disconnect, NSMenuItem::separatorItem(mtm), quit]);
    submenu(
        ns_string!("Edit"),
        &[
            item(ns_string!("Cut"), sel!(cut:), ns_string!("x")),
            item(ns_string!("Copy"), sel!(copy:), ns_string!("c")),
            item(ns_string!("Paste"), sel!(paste:), ns_string!("v")),
            item(ns_string!("Select All"), sel!(selectAll:), ns_string!("a")),
        ],
    );
    menu
}
