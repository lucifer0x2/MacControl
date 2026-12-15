//! The menus of the host's app in the window's title bar: a pull-down for each
//! menu of its menu bar. An item chosen here is chosen there by the host, for
//! this window, as the user would; what the app's own shortcuts do still goes
//! to the window as keys.
//!
//! The menus are asked for when the window opens, when it becomes the one the
//! user works in, when a menu opens and after every choice. What comes while a
//! menu is open is shown once it has closed.

use super::Voice;
use crate::clean::clean;
use crate::helper::FromWindow;
use macremote_proto::{MenuItem, MenuOutcome, ViewKey};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBeep, NSControlStateValueOn, NSLayoutAttribute, NSMenu, NSMenuDelegate, NSMenuItem, NSPopUpButton,
    NSStackView, NSTitlebarAccessoryViewController, NSUserInterfaceLayoutOrientation,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

/// As high as the title bar.
const HEIGHT: f64 = 28.0;
/// How long a choice made in a window without the focus waits for it.
const WAITS_AT_MOST: Duration = Duration::from_secs(1);

pub(super) struct Shared {
    voice: Voice,
    stack: Retained<NSStackView>,
    /// The view of the window that the menus are for.
    key: Cell<Option<ViewKey>>,
    /// The menus as shown, and the newest request for them.
    shown: RefCell<Vec<MenuItem>>,
    asked: Cell<u32>,
    chosen: Cell<u32>,
    /// What came while a menu was open.
    later: RefCell<Option<Vec<MenuItem>>>,
    open: Cell<u32>,
    /// Whether the window has the focus, and a choice that waits for it, with
    /// when it was made.
    focused: Cell<bool>,
    waiting: RefCell<Option<(FromWindow, Instant)>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; it only serves as the
    // target and delegate of the menus, on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacControlRemoteMenus"]
    #[ivars = Shared]
    pub(super) struct TitleMenus;

    unsafe impl NSObjectProtocol for TitleMenus {}

    unsafe impl NSMenuDelegate for TitleMenus {
        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, _menu: &NSMenu) {
            self.ivars().open.set(self.ivars().open.get() + 1);
            self.ask();
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            let open = &self.ivars().open;
            open.set(open.get().saturating_sub(1));
            let nothing: Option<&AnyObject> = None;
            // Not while AppKit is still closing it.
            // SAFETY: this class has the method, which takes nothing.
            unsafe {
                let _: () = msg_send![self, performSelector: sel!(showLater), withObject: nothing, afterDelay: 0.0f64];
            }
        }
    }

    impl TitleMenus {
        #[unsafe(method(chooseItem:))]
        fn choose_item(&self, item: &NSMenuItem) {
            let shared = self.ivars();
            let path = item.representedObject().and_then(|text| text.downcast::<NSString>().ok());
            let Some(path) = path.and_then(|text| path_of(&text.to_string())) else { return };
            let title = MenuItem::at(&shared.shown.borrow(), &path).map(|item| item.title.clone());
            let (Some(key), Some(title)) = (shared.key.get(), title) else { return };
            shared.chosen.set(shared.chosen.get() + 1);
            let choice = FromWindow::PressMenu { key, request: shared.chosen.get(), path, title };
            if shared.focused.get() {
                return shared.voice.say(choice);
            }
            // As a click into the window would: it gets the focus first, and the
            // host hears of that before the choice, which is for it only.
            *shared.waiting.borrow_mut() = Some((choice, Instant::now()));
            NSApplication::sharedApplication(self.mtm()).activate();
            if let Some(window) = shared.stack.window() {
                window.makeKeyAndOrderFront(None);
            }
        }

        #[unsafe(method(showLater))]
        fn show_later(&self) {
            if self.ivars().open.get() == 0 {
                if let Some(menus) = self.ivars().later.take() {
                    self.show(menus);
                }
            }
        }
    }
);

impl TitleMenus {
    pub fn new(mtm: MainThreadMarker, voice: Voice) -> Retained<TitleMenus> {
        let stack = NSStackView::new(mtm);
        stack.setOrientation(NSUserInterfaceLayoutOrientation::Horizontal);
        stack.setSpacing(0.0);
        stack.setFrameSize(NSSize::new(0.0, HEIGHT));
        let shared = Shared {
            voice,
            stack,
            key: Cell::default(),
            shown: RefCell::default(),
            asked: Cell::default(),
            chosen: Cell::default(),
            later: RefCell::default(),
            open: Cell::default(),
            focused: Cell::default(),
            waiting: RefCell::default(),
        };
        // SAFETY: NSObject's initialiser.
        unsafe { msg_send![super(TitleMenus::alloc(mtm).set_ivars(shared)), init] }
    }

    /// For the window's title bar, on its trailing side.
    pub fn accessory(&self) -> Retained<NSTitlebarAccessoryViewController> {
        let accessory = NSTitlebarAccessoryViewController::new(self.mtm());
        accessory.setView(&self.ivars().stack);
        accessory.setLayoutAttribute(NSLayoutAttribute::Trailing);
        accessory
    }

    /// The window shows this view now. A new one is asked for its menus.
    pub fn follow(&self, key: Option<ViewKey>) {
        if self.ivars().key.replace(key) != key {
            self.ask();
        }
    }

    /// The window has the focus now, or has lost it. It is asked for the menus
    /// as it gets it, and a choice that waited for it goes.
    pub fn focus(&self, on: bool) {
        let shared = self.ivars();
        shared.focused.set(on);
        let waiting = shared.waiting.take();
        if on {
            // Much later it would surprise whoever made it.
            if let Some((choice, _)) = waiting.filter(|(_, made)| made.elapsed() < WAITS_AT_MOST) {
                shared.voice.say(choice);
            }
            self.ask();
        }
    }

    /// Asks the host for the menus as they are now.
    pub fn ask(&self) {
        let shared = self.ivars();
        if let Some(key) = shared.key.get() {
            shared.asked.set(shared.asked.get() + 1);
            shared.voice.say(FromWindow::ListMenus { key, request: shared.asked.get() });
        }
    }

    /// The host's answer. Only the newest counts.
    pub fn take(&self, key: ViewKey, request: u32, menus: Vec<MenuItem>) {
        let shared = self.ivars();
        if shared.key.get() != Some(key) || shared.asked.get() != request {
            return;
        }
        if shared.open.get() > 0 {
            *shared.later.borrow_mut() = Some(menus);
        } else {
            self.show(menus);
        }
    }

    /// What became of a choice: anything but done is worth a sound.
    pub fn pressed(&self, key: ViewKey, outcome: MenuOutcome) {
        if self.ivars().key.get() != Some(key) {
            return;
        }
        if outcome != MenuOutcome::Done {
            NSBeep();
        }
        // An item may have been checked, or the menus have changed.
        self.ask();
    }

    fn show(&self, menus: Vec<MenuItem>) {
        let shared = self.ivars();
        if *shared.shown.borrow() == menus {
            return;
        }
        let stack = &shared.stack;
        for view in stack.arrangedSubviews().iter() {
            stack.removeArrangedSubview(&view);
            view.removeFromSuperview();
        }
        let mtm = self.mtm();
        for (index, menu) in menus.iter().enumerate() {
            let button = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::ZERO, true);
            button.setBordered(false);
            let items = NSMenu::new(mtm);
            items.setAutoenablesItems(false);
            // A pull-down shows its first item as its title.
            let heading = NSMenuItem::new(mtm);
            heading.setTitle(&NSString::from_str(&clean(menu.title.as_str())));
            items.addItem(&heading);
            self.fill(&items, &menu.items, &mut vec![index as u16]);
            items.setDelegate(Some(ProtocolObject::from_ref(self)));
            button.setMenu(Some(&items));
            button.sizeToFit();
            stack.addArrangedSubview(&button);
        }
        stack.setFrameSize(NSSize::new(stack.fittingSize().width, HEIGHT));
        *shared.shown.borrow_mut() = menus;
    }

    /// `path` leads to the menu that `items` are in.
    fn fill(&self, menu: &NSMenu, items: &[MenuItem], path: &mut Vec<u16>) {
        let mtm = self.mtm();
        for (index, item) in items.iter().enumerate() {
            if item.separator {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            }
            let entry = NSMenuItem::new(mtm);
            entry.setTitle(&NSString::from_str(&clean(item.title.as_str())));
            entry.setEnabled(item.enabled);
            if item.checked {
                entry.setState(NSControlStateValueOn);
            }
            path.push(index as u16);
            if item.items.is_empty() {
                // SAFETY: this class has the action, and outlives the menus; the
                // object is a string, which `choose_item` expects.
                unsafe {
                    entry.setTarget(Some(self));
                    entry.setAction(Some(sel!(chooseItem:)));
                    entry.setRepresentedObject(Some(&NSString::from_str(&path_text(path))));
                }
            } else {
                let submenu = NSMenu::new(mtm);
                submenu.setAutoenablesItems(false);
                self.fill(&submenu, &item.items, path);
                entry.setSubmenu(Some(&submenu));
            }
            path.pop();
            menu.addItem(&entry);
        }
    }
}

fn path_text(path: &[u16]) -> String {
    path.iter().map(u16::to_string).collect::<Vec<_>>().join(".")
}

fn path_of(text: &str) -> Option<Vec<u16>> {
    text.split('.').map(|index| index.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_reads_back_from_its_text() {
        assert_eq!(path_text(&[1, 0, 12]), "1.0.12");
        assert_eq!(path_of("1.0.12"), Some(vec![1, 0, 12]));
        assert_eq!(path_of(&path_text(&[3])), Some(vec![3]));
        assert_eq!(path_of("1..2"), None);
        assert_eq!(path_of("x"), None);
    }
}
