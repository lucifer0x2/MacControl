//! What the test app can be told to do, one command a line:
//!
//!     sheet N | unsheet N      a sheet on window N (1 or 2)
//!     dialog | undialog        a dialog that blocks the whole app
//!     panel | unpanel          a floating panel over both windows
//!     popup | unpopup          the same on the level of menus, but no menu
//!     menu | unmenu            a menu on window 1
//!     size N WIDTH HEIGHT      as if the app had resized it
//!     title N TEXT
//!     close N                  and keep it, as some apps do
//!     minimise N
//!     fullscreen N             there and back; the display changes to its Space
//!     front N                  to the front, and with it the Space it is on
//!     hide                     the whole app
//!     steal N MS | steal 0 0   window N takes the focus every so often
//!     hang SECONDS             stops answering, also to Accessibility
//!     state                    what the app itself says is active, main, key

use super::*;
use objc2_app_kit::{NSMenu, NSPopUpMenuWindowLevel};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::Duration;

/// Counts the `steal` commands; only the newest goes on.
static STEALING: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static MENU: RefCell<Option<Retained<NSMenu>>> = const { RefCell::new(None) };
}

pub fn act(line: &str) {
    let mtm = MainThreadMarker::new().expect("on_main runs on the main thread");
    let words: Vec<&str> = line.split_whitespace().collect();
    let number = |index: usize| words.get(index).and_then(|word| word.parse::<f64>().ok()).unwrap_or(0.0);
    let window = SHOWN.with_borrow(|shown| shown.windows.get((number(1) as usize).wrapping_sub(1)).cloned());
    match (words.first().copied().unwrap_or(""), window) {
        ("sheet", Some(window)) => {
            let sheet = super::window(mtm, frame(0.0, 0.0, 260.0, 120.0), "", &NSColor::systemYellowColor());
            window.beginSheet_completionHandler(&sheet, None);
            SHOWN.with_borrow_mut(|shown| shown.sheet = Some(sheet));
        }
        ("unsheet", Some(window)) => {
            if let Some(sheet) = SHOWN.with_borrow_mut(|shown| shown.sheet.take()) {
                window.endSheet(&sheet);
            }
        }
        ("size", Some(window)) => window.setContentSize(NSSize::new(number(2), number(3))),
        ("title", Some(window)) => window.setTitle(&NSString::from_str(&words[2..].join(" "))),
        ("close", Some(window)) => window.close(),
        ("minimise", Some(window)) => window.miniaturize(None),
        ("fullscreen", Some(window)) => window.toggleFullScreen(None),
        ("front", Some(window)) => {
            window.makeKeyAndOrderFront(None);
            NSApplication::sharedApplication(mtm).activate();
        }
        ("hide", _) => NSApplication::sharedApplication(mtm).hide(None),
        ("dialog", _) => on_main(dialog),
        ("undialog", _) => {
            if SHOWN.with_borrow_mut(|shown| shown.dialog.take()).is_some() {
                NSApplication::sharedApplication(mtm).stopModal();
            }
        }
        ("panel", _) => show_panel(mtm, NSFloatingWindowLevel),
        ("popup", _) => show_panel(mtm, NSPopUpMenuWindowLevel),
        ("unpanel" | "unpopup", _) => {
            if let Some(panel) = SHOWN.with_borrow_mut(|shown| shown.panel.take()) {
                panel.close();
            }
        }
        ("menu", _) => on_main(menu),
        ("unmenu", _) => {
            if let Some(menu) = MENU.take() {
                menu.cancelTrackingWithoutAnimation();
            }
        }
        ("steal", window) => {
            let turn = STEALING.fetch_add(1, SeqCst) + 1;
            if window.is_some() {
                steal(turn, number(1) as usize - 1, Duration::from_millis(number(2) as u64));
            }
        }
        ("hang", _) => std::thread::sleep(Duration::from_secs_f64(number(1))),
        ("state", _) => state(mtm),
        _ => println!("not understood: {line}"),
    }
    println!("did {line}");
}

fn show_panel(mtm: MainThreadMarker, level: NSWindowLevel) {
    let panel = panel(mtm, frame(150.0, 250.0, 1200.0, 420.0), level);
    panel.orderFrontRegardless();
    SHOWN.with_borrow_mut(|shown| shown.panel = Some(panel));
}

/// Returns only when the dialog is over.
fn dialog() {
    let mtm = MainThreadMarker::new().expect("on_main runs on the main thread");
    let dialog = window(mtm, frame(900.0, 640.0, 300.0, 140.0), "A dialog", &NSColor::systemGreenColor());
    SHOWN.with_borrow_mut(|shown| shown.dialog = Some(dialog.clone()));
    NSApplication::sharedApplication(mtm).runModalForWindow(&dialog);
    dialog.close();
}

/// Returns only when the menu is closed.
fn menu() {
    let mtm = MainThreadMarker::new().expect("on_main runs on the main thread");
    let menu = NSMenu::new(mtm);
    for item in ["One", "Two", "Three"] {
        // SAFETY: no action, so nothing is called.
        unsafe { menu.addItemWithTitle_action_keyEquivalent(&NSString::from_str(item), None, &NSString::new()) };
    }
    MENU.set(Some(menu.clone()));
    let view = SHOWN.with_borrow(|shown| shown.windows.first().and_then(|window| window.contentView()));
    menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(100.0, 200.0), view.as_deref());
}

fn steal(turn: u32, index: usize, every: Duration) {
    std::thread::spawn(move || {
        while STEALING.load(SeqCst) == turn {
            std::thread::sleep(every);
            on_main(move || {
                let mtm = MainThreadMarker::new().expect("on_main runs on the main thread");
                if let Some(window) = SHOWN.with_borrow(|shown| shown.windows.get(index).cloned()) {
                    window.orderFrontRegardless(); // also while the app is not active
                    window.makeKeyAndOrderFront(None);
                    #[allow(deprecated)] // `activate` asks, and this is meant to be rude
                    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
                }
            });
        }
    });
}

fn state(mtm: MainThreadMarker) {
    let active = NSApplication::sharedApplication(mtm).isActive();
    let windows = SHOWN.with_borrow(|shown| shown.windows.clone());
    let say =
        |w: &Retained<NSWindow>| format!("{} main={} key={}", w.windowNumber(), w.isMainWindow(), w.isKeyWindow());
    println!("active={active} {}", windows.iter().map(say).collect::<Vec<_>>().join(", "));
}
