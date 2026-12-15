//! What the main thread holds: the window with its picture, and what follows
//! for them from the news about the host's window.

mod size;

use super::blank::{empty_window, picture_layer, FIRST_SIZE};
use super::fit::Fit;
use super::gate::Situation;
use super::identity::Identity;
use super::menubar::TitleMenus;
use super::overlay::Overlay;
use super::view::RemoteView;
use super::words::words;
use super::{menu, name, Voice};
use crate::helper::FromWindow;
use crate::icon;
use macremote_proto::{Control, MenuItem, MenuOutcome, ViewKey};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions, NSView, NSWindow};
use objc2_av_foundation::AVSampleBufferDisplayLayer;
use objc2_foundation::{NSBundle, NSPoint, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};

pub(super) struct Ui {
    pub window: Retained<NSWindow>,
    pub layer: Retained<AVSampleBufferDisplayLayer>,
    view: Retained<RemoteView>,
    overlay: Overlay,
    voice: Voice,
    identity: RefCell<Identity>,
    situation: Cell<Situation>,
    fit: RefCell<Fit>,
    /// The window is changing its size and it is not the user who does it.
    adjusting: Cell<bool>,
    opened: Cell<bool>,
    /// It has had a size of the host's window.
    placed: Cell<bool>,
    covers: Cell<(u16, u16)>,
    /// Those of the host's app, in the title bar.
    menus: Retained<TitleMenus>,
}

impl Ui {
    pub fn new(mtm: MainThreadMarker, voice: Voice) -> Ui {
        let window = empty_window(mtm);
        let all = NSRect::new(NSPoint::ZERO, FIRST_SIZE);
        let content = NSView::initWithFrame(NSView::alloc(mtm), all);
        let view = RemoteView::new(mtm, all, voice.clone());
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let layer = picture_layer();
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        content.addSubview(&view);
        let overlay = Overlay::new(mtm, &content);
        window.setContentView(Some(&content));
        window.makeFirstResponder(Some(&view));
        let menus = TitleMenus::new(mtm, voice.clone());
        window.addTitlebarAccessoryViewController(&menus.accessory());
        Ui {
            window,
            layer,
            view,
            overlay,
            voice,
            identity: RefCell::default(),
            situation: Cell::default(),
            fit: RefCell::default(),
            adjusting: Cell::default(),
            opened: Cell::default(),
            placed: Cell::default(),
            covers: Cell::default(),
            menus,
        }
    }

    /// Takes on the name and icon.
    pub fn introduce(&self, identity: Identity) {
        *self.identity.borrow_mut() = identity;
        self.rename();
        self.show_icon();
        self.look_again();
    }

    /// The same, and opens the window.
    pub fn open(&self, identity: Identity) {
        self.introduce(identity);
        if self.opened.replace(true) {
            return;
        }
        let app = NSApplication::sharedApplication(self.window.mtm());
        // A bare program is no app until it says so, and has to come forward
        // itself. An app was brought forward by what opened it, if at all.
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            app.activate();
        }
        self.window.center();
        self.fit.borrow_mut().settled(self.content());
        self.voice.say(FromWindow::Opened);
        self.window.makeKeyAndOrderFront(None);
        self.report_covers();
    }

    pub fn set_title(&self, title: &str) {
        self.identity.borrow_mut().title = title.to_string();
        self.window.setTitle(&NSString::from_str(&self.identity.borrow().title()));
    }

    pub fn set_icon(&self, png: &[u8]) {
        self.identity.borrow_mut().icon = Some(png.to_vec());
        self.show_icon();
    }

    /// Says what there is to say now. Some of it goes away with time alone.
    pub fn look_again(&self) {
        let left = self.view.pausing();
        self.overlay.show(&words(&self.situation.get(), &self.identity.borrow().host(), left.is_some()));
        let Some(delegate) = self.window.delegate() else { return };
        let nothing: Option<&AnyObject> = None;
        // SAFETY: the delegate has this method, which takes nothing, and lives as
        // long as the program.
        unsafe {
            let target: &AnyObject = (*delegate).as_ref();
            let class = class!(NSObject);
            let _: () = msg_send![class, cancelPreviousPerformRequestsWithTarget: target, selector: sel!(lookAgain), object: nothing];
            if let Some(after) = left.map(|left| left.as_secs_f64()) {
                let _: () = msg_send![target, performSelector: sel!(lookAgain), withObject: nothing, afterDelay: after];
            }
        }
    }

    /// Brings the window in line with what is known of the host's.
    pub fn follow(&self, situation: Situation) {
        self.situation.set(situation);
        self.view.set_situation(situation);
        self.menus.follow(situation.state.map(|(key, _)| key));
        self.look_again();
        let Some((key, state)) = situation.state else { return };
        if situation.can_be_resized() {
            self.window.setContentResizeIncrements(NSSize::new(1.0, 1.0));
        } else {
            // It can only be scaled, so it keeps its shape.
            self.window.setContentAspectRatio(NSSize::new(state.points.width().into(), state.points.height().into()));
        }
        let content = self.fit.borrow_mut().told(key, state.points, state.resize, self.room());
        // In the middle until the user puts it somewhere, and that only once.
        let first = !self.placed.replace(true);
        if let Some(content) = content {
            self.take_on(content, first);
        }
    }

    /// For tests: what the window says over its picture.
    pub fn words(&self) -> String {
        self.overlay.text()
    }

    /// The host's answer about its app's menus.
    pub fn take_menus(&self, key: ViewKey, request: u32, menus: Vec<MenuItem>) {
        self.menus.take(key, request, menus);
    }

    pub fn menu_pressed(&self, key: ViewKey, outcome: MenuOutcome) {
        self.menus.pressed(key, outcome);
    }

    pub fn focus(&self, on: bool) {
        match on {
            true => self.view.begin_anew(),
            false => self.view.let_go(),
        }
        self.voice.say(FromWindow::Focus(on));
        // After the focus, which a choice waits for.
        self.menus.focus(on);
    }

    pub fn can_close_on_host(&self) -> bool {
        self.situation.get().control() == Some(Control::Allowed)
    }

    pub fn close_on_host(&self) {
        if self.can_close_on_host() {
            self.view.close_on_host();
        }
    }

    /// The program is about to end.
    pub fn leave(&self) {
        self.view.let_go();
        self.voice.say_last(FromWindow::Closed);
    }

    fn rename(&self) {
        let identity = self.identity.borrow();
        let mtm = self.window.mtm();
        self.window.setTitle(&NSString::from_str(&identity.title()));
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&menu::main_menu(mtm, &identity)));
        name::set(&identity.name());
    }

    fn show_icon(&self) {
        let icon = icon::of_remote_app(self.identity.borrow().icon.as_deref());
        // SAFETY: called on the main thread with an image nobody else has.
        unsafe { NSApplication::sharedApplication(self.window.mtm()).setApplicationIconImage(Some(&icon)) };
    }
}
