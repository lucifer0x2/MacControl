//! The application: one window with, in its title bar, the status text, the
//! session and clipboard buttons and the maximum-resolution pop-up. It shows a
//! form for the host's address until a host is chosen, and from then on the
//! video, or that it is paused (see `ui`).

mod chrome;
mod clipboard_menu;
mod connect;
mod host_switch;
mod proxy;
mod pull_down;
mod session_menu;
mod standby;
mod ui;

use crate::display::VideoSink;
use crate::input::VideoView;
use crate::net::{Link, Route};
use crate::recent;
use connect::ConnectForm;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSWindowDelegate};
use objc2_av_foundation::{AVLayerVideoGravityResizeAspect, AVSampleBufferDisplayLayer};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use proxy::UiProxy;
use standby::StandbyView;
use std::cell::OnceCell;
use std::sync::Arc;
use ui::Ui;

/// How the viewer was started.
pub struct Start {
    /// Connect to this host at once instead of asking.
    pub peer: Option<String>,
    pub remote_command: String,
    pub keep_cursor: bool,
}

struct Ivars {
    ui: OnceCell<Ui>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `Delegate` has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteViewerDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _app: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.close();
            }
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            // During a live resize this fires for every step; wait for the end.
            if let Some(ui) = self.ivars().ui.get().filter(|ui| !ui.window.inLiveResize()) {
                ui.report_max_resolution();
            }
        }

        /// The user may come back from System Settings or a terminal.
        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            if let Some(ui) = self.ivars().ui.get().filter(|ui| ui.form.view.window().is_some()) {
                ui.refresh_host_switch();
            }
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn window_did_end_live_resize(&self, _notification: &NSNotification) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.report_max_resolution();
            }
        }
    }

    impl Delegate {
        #[unsafe(method(connectClicked:))]
        fn connect_clicked(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.connect_typed();
            }
        }

        #[unsafe(method(disconnect:))]
        fn disconnect(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.disconnect();
                ui.show_form(None);
            }
        }

        #[unsafe(method(pauseSession:))]
        fn pause_session(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.pause(false);
                ui.show_standby();
            }
        }

        #[unsafe(method(pauseAndLock:))]
        fn pause_and_lock(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.pause(true);
                ui.show_standby();
            }
        }

        #[unsafe(method(resumeSession:))]
        fn resume_session(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.resume();
                ui.show_standby();
            }
        }

        #[unsafe(method(maxResolutionChanged:))]
        fn max_resolution_changed(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.report_max_resolution();
                ui.give_keys_back();
            }
        }

        #[unsafe(method(sendClipboard:))]
        fn send_clipboard(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.send_clipboard();
                ui.give_keys_back();
            }
        }

        #[unsafe(method(fetchClipboard:))]
        fn fetch_clipboard(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.link.fetch_clipboard();
                ui.give_keys_back();
            }
        }

        #[unsafe(method(clipboardSyncSwitched:))]
        fn clipboard_sync_switched(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.switch_clipboard_sync();
                ui.give_keys_back();
            }
        }

        #[unsafe(method(hostSwitched:))]
        fn host_switched(&self, _sender: Option<&AnyObject>) {
            if let Some(ui) = self.ivars().ui.get() {
                ui.switch_host();
            }
        }
    }
);

pub fn run(start: Start) {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    let link = Link::new();
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1280.0, 832.0));
    let window = chrome::window(mtm, frame);

    // SAFETY: plain object creation and property setters.
    let layer = unsafe {
        let layer = AVSampleBufferDisplayLayer::new();
        if let Some(gravity) = AVLayerVideoGravityResizeAspect {
            layer.setVideoGravity(gravity);
        }
        layer
    };
    let view = VideoView::new(mtm, frame, link.clone());
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);
    window.setContentView(Some(&view));

    let delegate: Retained<Delegate> = {
        let this = Delegate::alloc(mtm).set_ivars(Ivars { ui: OnceCell::new() });
        // SAFETY: NSObject's initialiser.
        unsafe { msg_send![super(this), init] }
    };
    app.setMainMenu(Some(&chrome::main_menu(mtm, &delegate)));
    let chrome::TopBar { bar, status, popup, clipboard, session } = chrome::top_bar(mtm, &delegate);
    window.addTitlebarAccessoryViewController(&bar);
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let form = ConnectForm::new(mtm, &delegate, &recent::load());
    let Start { peer, remote_command, keep_cursor } = start;
    let proxy = UiProxy::new(delegate.clone(), mtm);
    let ui = Ui {
        window: window.clone(),
        view,
        layer: layer.clone(),
        form,
        standby: StandbyView::new(mtm, &delegate),
        paused: Default::default(),
        status,
        popup,
        clipboard,
        session,
        link: link.clone(),
        remote_command,
        keep_cursor,
        peer: Default::default(),
        host_busy: Default::default(),
        proxy: proxy.clone(),
    };
    if delegate.ivars().ui.set(ui).is_err() {
        unreachable!("the user interface is set once");
    }
    link.start(Some(Box::new(VideoSink::new(&layer))), Arc::new(proxy));
    let ui = delegate.ivars().ui.get().expect("just set");
    match peer {
        Some(peer) => {
            ui.show_video(&peer);
            let route = Route { peer, remote_command: ui.remote_command.clone(), options: Default::default() };
            link.connect(route, true);
        }
        None => ui.show_form(None),
    }

    window.center();
    window.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    app.run();
}
