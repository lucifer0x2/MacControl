//! From the address in the form to the host's picture, and back to the form.

use super::opener::Picked;
use super::picker::model::{why_ended, why_not_opened, Remark};
use super::situation::{Face, Situation};
use super::ui::Ui;
use crate::net::{check_peer, Route, Session, WindowEnd};
use crate::recent;
use macremote_proto::{MaxRes, WindowInfo};
use objc2::MainThreadOnly;
use objc2_app_kit::{NSApplication, NSRequestUserAttentionType, NSWorkspace};
use objc2_foundation::{ns_string, NSSize, NSString, NSURL};

impl Ui {
    /// The Connect button: checks the address and connects, or says what is wrong.
    pub fn connect_typed(&self) {
        match check_peer(&self.form.typed()) {
            Ok(peer) => self.connect(peer, false),
            Err(problem) => self.form.show_error(problem),
        }
    }

    pub fn connect(&self, peer: String, retry: bool) {
        self.expect(&peer);
        let options = self.transport.clone();
        let route = Route { peer, remote_command: self.remote_command.clone(), options };
        self.link.connect(route, retry);
    }

    /// Leaves the form for what the connection to `peer` fills once it is up.
    pub fn expect(&self, peer: &str) {
        self.window.setTitle(&NSString::from_str(&format!("{} — {peer}", super::chrome::NAME)));
        *self.peer.borrow_mut() = Some(peer.to_string());
        self.fitted.set(None);
        self.forget_windows();
        self.refresh();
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

    /// The host answered: it goes first in the recent hosts. An address that
    /// never worked is not worth offering again.
    pub fn on_connected(&self, connected: bool) {
        self.refresh();
        // By now the user may have left, or be on the way to another host.
        let connected = connected && self.link.connected();
        if let Some(peer) = self.peer.borrow().as_deref().filter(|_| connected) {
            recent::remember(peer);
            self.form.set_recent(&recent::load());
        }
    }

    /// Back to the address field, with why the last attempt failed if it did.
    pub fn show_form(&self, error: Option<&str>) {
        *self.peer.borrow_mut() = None;
        self.refresh();
        // The last host's last picture must not greet the next one.
        // SAFETY: the renderer takes a flush from any thread.
        unsafe { self.layer.sampleBufferRenderer().flushWithRemovalOfDisplayedImage_completionHandler(true, None) };
        self.window.setTitle(&NSString::from_str(super::chrome::NAME));
        self.forget_windows();
        self.form.show_error(error.unwrap_or(""));
        self.window.makeFirstResponder(Some(&self.form.field));
        self.status.setStringValue(ns_string!("Not connected"));
        self.refresh_host_switch();
    }

    /// The host cannot do without Desktop, and the user wants to.
    pub fn on_views_missing(&self) {
        self.show_form(None);
        self.form.offer_desktop();
    }

    /// Tells the host the chosen ceiling and how many pixels the video covers.
    pub fn report_max_resolution(&self) {
        if self.view.window().is_none() {
            return;
        }
        let cap = MaxRes::ALL.get(self.popup.indexOfSelectedItem() as usize).copied().unwrap_or_default();
        let rect = self.view.video_rect();
        let scale = self.window.backingScaleFactor();
        let pixels = |points: f64| (points * scale).round().clamp(0.0, u16::MAX as f64) as u16;
        self.link.set_max_resolution(cap, pixels(rect.size.width), pixels(rect.size.height));
    }

    /// Gives the window the host display's shape, as large as fits comfortably.
    /// When Desktop was only off for a while, it keeps the size it has.
    pub fn fit_window(&self, width: u32, height: u32) {
        self.view.set_video_size(width, height);
        if self.face.get() != Some(Face::Desktop) {
            return;
        }
        let (w, h) = (width as f64, height as f64);
        self.window.setContentAspectRatio(NSSize::new(w, h));
        let fitted_before = self.fitted.replace(Some((width, height))) == Some((width, height));
        if !fitted_before || self.link.session() != Session::Views {
            let room = self.window.screen().map_or(NSSize::new(1440.0, 900.0), |s| s.visibleFrame().size);
            let scale = (room.width * 0.8 / w)
                .min(room.height * 0.8 / h)
                .min(1.0 / self.window.backingScaleFactor().max(1.0))
                .max(0.1);
            self.window.setContentSize(NSSize::new((w * scale).round(), (h * scale).round()));
            self.window.center();
        }
        self.report_max_resolution();
    }

    /// The host's windows to pick from, wherever there is room for them.
    pub fn show_picker(&self) {
        let now = Situation::of(&self.link, self.peer.borrow().is_some());
        if now.offer().open_window.is_err() {
            return;
        }
        match now.face() {
            Face::Desktop => self.panel.open(&self.picker),
            _ => self.show_window(),
        }
        self.picker.ask_again();
    }

    fn forget_windows(&self) {
        self.unexplained.set(false);
        self.picker.forget();
    }

    /// Something went wrong with a remote window, or it is gone: the picker says
    /// so, and comes up for that where it is not shown.
    pub fn explain(&self, problem: &'static str) {
        if self.peer.borrow().is_none() {
            return; // the user has left, and all windows with them
        }
        self.picker.say(Some(Remark::Problem(problem)));
        self.unexplained.set(true);
        self.refresh();
        // Where the app is behind others, its entry in the Dock moves once.
        let app = NSApplication::sharedApplication(self.window.mtm());
        app.requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }

    /// The user picked this one.
    pub fn open_picked(&self, window: WindowInfo) {
        let Some(host) = self.peer.borrow().clone() else { return };
        let proxy = self.proxy.clone();
        let problem = Box::new(move |why| proxy.on_main(move |ui| ui.explain(why)));
        self.picker.say(None);
        match self.opener.open(&self.link, Picked { window, host }, problem) {
            Ok(()) => {
                self.panel.close();
                self.refresh();
            }
            Err(why) => self.explain(why_not_opened(why)),
        }
    }

    pub fn on_window_ended(&self, why: WindowEnd) {
        match why_ended(why) {
            Some(Remark::Problem(problem)) => self.explain(problem),
            remark => {
                self.refresh();
                // The status says it too, and beside Desktop that is enough.
                if self.face.get() == Some(Face::Windows) {
                    self.picker.say(remark);
                }
            }
        }
        // It may have closed others, or itself.
        if self.face.get() == Some(Face::Windows) || self.panel.is_open() {
            self.picker.ask_again();
        }
    }
}
