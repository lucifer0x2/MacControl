//! What the main thread holds after start-up, and the window's faces: the form
//! while not connected, the video once a host is chosen, and in its place that
//! the session is paused.

use super::clipboard_menu::ClipboardMenu;
use super::connect::ConnectForm;
use super::proxy::UiProxy;
use super::session_menu::SessionMenu;
use super::standby::{describe, StandbyView};
use crate::input::VideoView;
use crate::net::{check_peer, Link, Route, Standby};
use crate::{recent, this_mac};
use macremote_proto::MaxRes;
use objc2::rc::Retained;
use objc2_app_kit::{NSPopUpButton, NSTextField, NSWindow, NSWorkspace};
use objc2_av_foundation::AVSampleBufferDisplayLayer;
use objc2_foundation::{ns_string, NSSize, NSString, NSURL};
use std::cell::{Cell, RefCell};

pub(super) struct Ui {
    pub window: Retained<NSWindow>,
    pub view: Retained<VideoView>,
    pub layer: Retained<AVSampleBufferDisplayLayer>,
    pub form: ConnectForm,
    pub standby: StandbyView,
    /// The window says that the session is paused.
    pub paused: Cell<bool>,
    pub status: Retained<NSTextField>,
    pub popup: Retained<NSPopUpButton>,
    pub clipboard: ClipboardMenu,
    pub session: SessionMenu,
    pub link: std::sync::Arc<Link>,
    /// What ssh runs on the host, for every address typed.
    pub remote_command: String,
    /// Leave this Mac's cursor visible over the video.
    pub keep_cursor: bool,
    /// The host being connected to, kept in the recent hosts once reached:
    /// an address that never worked is not worth offering again.
    pub peer: RefCell<Option<String>>,
    /// The host on this Mac is being turned on or off.
    pub host_busy: Cell<bool>,
    pub proxy: UiProxy,
}

impl Ui {
    /// Tells the host the chosen ceiling and how many pixels the video covers.
    pub fn report_max_resolution(&self) {
        let cap = MaxRes::ALL.get(self.popup.indexOfSelectedItem() as usize).copied().unwrap_or_default();
        let rect = self.view.video_rect();
        let scale = self.window.backingScaleFactor();
        let pixels = |points: f64| (points * scale).round().clamp(0.0, u16::MAX as f64) as u16;
        self.link.set_max_resolution(cap, pixels(rect.size.width), pixels(rect.size.height));
    }

    /// Gives the window the host display's shape, as large as fits comfortably.
    pub fn fit_window(&self, width: u32, height: u32) {
        self.view.set_video_size(width, height);
        let (w, h) = (width as f64, height as f64);
        self.window.setContentAspectRatio(NSSize::new(w, h));
        let room = self.window.screen().map_or(NSSize::new(1440.0, 900.0), |s| s.visibleFrame().size);
        let scale = (room.width * 0.8 / w)
            .min(room.height * 0.8 / h)
            .min(1.0 / self.window.backingScaleFactor().max(1.0))
            .max(0.1);
        self.window.setContentSize(NSSize::new((w * scale).round(), (h * scale).round()));
        self.window.center();
        self.report_max_resolution();
    }

    /// The Connect button: checks the address and connects, or says what is wrong.
    pub fn connect_typed(&self) {
        match check_peer(&self.form.typed()) {
            Ok(peer) => {
                self.show_video(&peer);
                let route = Route { peer, remote_command: self.remote_command.clone(), options: Default::default() };
                self.link.connect(route, false);
            }
            Err(problem) => self.form.show_error(problem),
        }
    }

    /// Opens `url` in the user's default browser. The connection goes on by
    /// itself once the user is done there.
    pub fn open_in_browser(&self, url: &str) {
        let opened = NSURL::URLWithString(&NSString::from_str(url))
            .is_some_and(|target| NSWorkspace::sharedWorkspace().openURL(&target));
        if !opened {
            self.status.setStringValue(&NSString::from_str(&format!("Sign in to Tailscale at {url}")));
        }
    }

    /// The host answered: it goes first in the recent hosts.
    pub fn on_connected(&self, connected: bool) {
        self.leave_cursor_to_host(connected);
        self.refresh_menus();
        if let Some(peer) = self.peer.borrow().as_deref().filter(|_| connected) {
            recent::remember(peer);
            self.form.set_recent(&recent::load());
        }
    }

    /// This Mac's cursor is hidden over the video only while there is a picture
    /// with the host's in it.
    fn leave_cursor_to_host(&self, connected: bool) {
        self.view.set_hide_cursor(connected && !self.keep_cursor);
    }

    fn refresh_menus(&self) {
        let host = self.paused.get() || self.view.window().is_some();
        self.clipboard.set_usable(host && self.link.clipboard_usable());
        self.session.show(host, self.link.standby_usable(), self.link.standby());
    }

    /// Brings the window in line with `Link::standby`, which may have changed
    /// again since this was called for.
    pub fn show_standby(&self) {
        let standby = self.link.standby();
        let paused = standby != Standby::Off;
        if paused {
            self.standby.show(standby);
            self.status.setStringValue(&NSString::from_str(describe(standby).title));
        }
        if self.paused.replace(paused) != paused {
            if paused {
                self.view.let_go();
                self.window.setContentView(Some(&self.standby.view));
            } else {
                self.window.setContentView(Some(&self.view));
                self.window.makeFirstResponder(Some(&self.view));
                // A connection that ended while it resumed leads here as well.
                self.leave_cursor_to_host(self.link.connected());
                self.view.take_over_pointer();
                self.report_max_resolution();
            }
        }
        self.refresh_menus();
    }

    /// Shows the video, which the connection to `peer` fills once it is up.
    pub fn show_video(&self, peer: &str) {
        *self.peer.borrow_mut() = Some(peer.to_string());
        self.window.setTitle(&NSString::from_str(&format!("{} — {peer}", super::chrome::NAME)));
        self.window.setContentView(Some(&self.view));
        self.window.makeFirstResponder(Some(&self.view));
        self.report_max_resolution();
        self.refresh_menus();
    }

    /// Back to the address field, with why the last attempt failed if it did.
    pub fn show_form(&self, error: Option<&str>) {
        self.view.let_go();
        self.paused.set(false);
        // The last host's last picture must not greet the next one.
        // SAFETY: the renderer takes a flush from any thread.
        unsafe { self.layer.sampleBufferRenderer().flushWithRemovalOfDisplayedImage_completionHandler(true, None) };
        self.window.setTitle(&NSString::from_str(super::chrome::NAME));
        // Resize increments replace the video's aspect ratio.
        self.window.setContentResizeIncrements(NSSize::new(1.0, 1.0));
        self.window.setContentView(Some(&self.form.view));
        self.refresh_menus();
        self.form.show_error(error.unwrap_or(""));
        self.window.makeFirstResponder(Some(&self.form.field));
        self.status.setStringValue(ns_string!("Not connected"));
        self.refresh_host_switch();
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
    }

    /// Shows how the host on this Mac stands, as soon as it has said so.
    pub fn refresh_host_switch(&self) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let access = this_mac::access();
            proxy.on_main(move |ui| {
                if !ui.host_busy.get() {
                    ui.form.host.show(&access);
                }
            });
        });
    }

    /// The user moved the switch: turns the host on this Mac on or off.
    pub fn switch_host(&self) {
        let on = self.form.host.wanted();
        self.host_busy.set(true);
        self.form.host.busy(if on { "Turning on…" } else { "Turning off…" });
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let outcome = this_mac::allow(on);
            let access = this_mac::access();
            proxy.on_main(move |ui| {
                ui.host_busy.set(false);
                match outcome {
                    Ok(()) => ui.form.host.show(&access),
                    Err(problem) => ui.form.host.show_problem(&access, &problem),
                }
            });
        });
    }
}
