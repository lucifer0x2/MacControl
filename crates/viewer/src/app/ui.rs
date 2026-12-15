//! What the main thread holds after start-up, and the window's faces: the form
//! while not connected, the video while Desktop is on, the host's windows while
//! it is off, and in their place that the session is paused (see `situation`).

use super::clipboard_menu::ClipboardMenu;
use super::connect::ConnectForm;
use super::main_menu::MainMenu;
use super::opener::WindowOpener;
use super::picker::Picker;
use super::picker_panel::PickerPanel;
use super::proxy::UiProxy;
use super::session_menu::SessionMenu;
use super::situation::{Face, Situation};
use super::standby::{describe, StandbyView};
use super::without_desktop::{LockedView, WithoutDesktop};
use crate::input::VideoView;
use crate::net::{Desktop, Link, Session};
use objc2::rc::Retained;
use objc2_app_kit::{NSPopUpButton, NSTextField, NSView, NSWindow};
use objc2_av_foundation::AVSampleBufferDisplayLayer;
use objc2_foundation::{NSSize, NSString};
use std::cell::{Cell, RefCell};

pub(super) struct Ui {
    pub window: Retained<NSWindow>,
    pub view: Retained<VideoView>,
    pub layer: Retained<AVSampleBufferDisplayLayer>,
    pub form: ConnectForm,
    pub standby: StandbyView,
    pub without_desktop: WithoutDesktop,
    pub locked: LockedView,
    pub picker: Retained<Picker>,
    pub panel: PickerPanel,
    /// `None` before the first.
    pub face: Cell<Option<Face>>,
    /// The user closed the window, and the app stays for its remote windows.
    pub hidden: Cell<bool>,
    /// The picker has something to say that the user could not see yet.
    pub unexplained: Cell<bool>,
    pub status: Retained<NSTextField>,
    pub popup: Retained<NSPopUpButton>,
    pub clipboard: ClipboardMenu,
    pub session: SessionMenu,
    pub menu: MainMenu,
    pub link: std::sync::Arc<Link>,
    pub opener: Box<dyn WindowOpener>,
    /// What ssh runs on the host, for every address typed.
    pub remote_command: String,
    /// What the connection to every address typed starts from.
    pub transport: macremote_transport::Options,
    /// Leave this Mac's cursor visible over the video.
    pub keep_cursor: bool,
    /// The host that was chosen, connected or not.
    pub peer: RefCell<Option<String>>,
    /// The size of the host's display that the window has been given.
    pub fitted: Cell<Option<(u32, u32)>>,
    /// The host on this Mac is being turned on or off.
    pub host_busy: Cell<bool>,
    pub proxy: UiProxy,
}

impl Ui {
    /// Brings the window, the menus and the switches in line with the link,
    /// which may have changed again since this was called for.
    pub fn refresh(&self) {
        let now = Situation::of(&self.link, self.peer.borrow().is_some());
        let face = now.face();
        let before = self.face.replace(Some(face));
        if before != Some(face) {
            self.change_face(before, face);
        }
        match face {
            Face::Paused => {
                self.standby.show(now.standby);
                self.status.setStringValue(&NSString::from_str(describe(now.standby).title));
            }
            Face::Locked => self.locked.show(self.link.open_windows()),
            Face::Desktop => self.leave_cursor_to_host(),
            Face::Form | Face::Windows => {}
        }
        let offer = now.offer();
        if face != Face::Desktop || now.session == Session::DesktopOnly {
            self.panel.close();
        } else if self.unexplained.get() {
            self.panel.show(&self.picker);
        }
        if face == Face::Windows || self.panel.is_open() {
            self.unexplained.set(false);
        }
        self.picker.update(&now, face == Face::Windows || self.panel.is_open());
        self.session.show(&offer);
        self.menu.show(&offer);
        self.clipboard.set_usable(offer.clipboard);
        self.form.set_desktop(offer.desktop);
        // It is about Desktop's picture only.
        self.popup.setEnabled(offer.desktop);
        if self.hidden.get() && self.link.open_windows() == 0 {
            // Nothing else of the app is left to see.
            self.bring_window_back();
        }
    }

    fn change_face(&self, before: Option<Face>, face: Face) {
        if before == Some(Face::Desktop) {
            self.view.let_go();
        }
        if !matches!(face, Face::Desktop | Face::Paused) {
            // Resize increments replace the video's aspect ratio.
            self.window.setContentResizeIncrements(NSSize::new(1.0, 1.0));
        }
        let content: &NSView = match face {
            Face::Form => &self.form.view,
            Face::Desktop => &self.view,
            Face::Paused => &self.standby.view,
            Face::Windows => &self.without_desktop.view,
            Face::Locked => &self.locked.view,
        };
        self.window.setContentView(Some(content));
        match face {
            Face::Desktop => {
                self.window.makeFirstResponder(Some(&self.view));
                self.leave_cursor_to_host();
                self.view.take_over_pointer();
                self.report_max_resolution();
            }
            Face::Windows => {
                self.panel.close();
                fill(&self.without_desktop.area, self.picker.view());
                self.window.makeFirstResponder(Some(self.picker.first_responder()));
            }
            Face::Form | Face::Paused | Face::Locked => {}
        }
    }

    /// This Mac's cursor is hidden over the video only while there is a picture
    /// with the host's in it.
    fn leave_cursor_to_host(&self) {
        let picture = self.link.connected() && self.link.desktop() == Desktop::On;
        self.view.set_hide_cursor(picture && !self.keep_cursor);
    }

    /// The user wants Desktop, or no longer. Holds for the next hosts as well.
    /// It is never on where nobody can see that.
    pub fn set_desktop(&self, on: bool) {
        self.link.set_desktop(on);
        self.refresh();
        if on {
            self.show_window();
        }
    }

    /// Keys go to the host again, not to the control just used.
    pub fn give_keys_back(&self) {
        if self.view.window().is_some() {
            self.window.makeFirstResponder(Some(&self.view));
        }
    }

    pub fn switch_clipboard_sync(&self) {
        let on = !self.link.clipboard_automatic();
        self.link.set_clipboard_automatic(on);
        self.clipboard.set_automatic(on);
        self.menu.set_clipboard_automatic(on);
    }

    /// The window has the keyboard, which Desktop gets if it is shown.
    pub fn on_key(&self) {
        self.link.set_desktop_focused(true);
        match self.face.get() {
            // The user may come back from System Settings or a terminal.
            Some(Face::Form) => self.refresh_host_switch(),
            // Or from having opened something on the host.
            Some(Face::Windows) if self.link.connected() => self.picker.ask_again(),
            _ => {}
        }
    }

    /// The user closes the window. That ends the app, unless remote windows are
    /// open: then only Desktop goes, and the window with it.
    pub fn may_close(&self) -> bool {
        if self.link.open_windows() == 0 {
            return true;
        }
        self.hidden.set(true);
        self.window.orderOut(None);
        self.set_desktop(false);
        false
    }

    /// After `may_close` has hidden it.
    pub fn bring_window_back(&self) {
        if self.hidden.get() {
            self.show_window();
        }
    }

    /// In front, wherever it was. Before the app has started it is nowhere.
    pub fn show_window(&self) {
        if self.hidden.replace(false) || self.window.isMiniaturized() || self.window.isVisible() {
            self.window.makeKeyAndOrderFront(None);
        }
    }
}

/// Puts `part` into `area`, from wherever it is.
pub(super) fn fill(area: &NSView, part: &NSView) {
    part.setFrame(area.bounds());
    area.addSubview(part);
}
