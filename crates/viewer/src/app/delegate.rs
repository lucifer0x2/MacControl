//! Where AppKit's events and the user's commands arrive, all on the main
//! thread. What they do is in `ui` and the modules beside it.

use super::ui::Ui;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSWindow, NSWindowDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol};
use std::cell::OnceCell;

pub(super) struct Ivars {
    ui: OnceCell<Ui>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `Delegate` has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteViewerDelegate"]
    #[ivars = Ivars]
    pub(super) struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _app: &NSApplication) -> bool {
            self.ui().is_none_or(|ui| ui.link.open_windows() == 0)
        }

        /// A click on the entry in the Dock.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            self.with_ui(Ui::bring_window_back);
            true
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            self.with_ui(|ui| ui.link.close());
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _window: &NSWindow) -> bool {
            self.ui().is_none_or(Ui::may_close)
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            // During a live resize this fires for every step; wait for the end.
            if let Some(ui) = self.ui().filter(|ui| !ui.window.inLiveResize()) {
                ui.report_max_resolution();
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            self.with_ui(Ui::on_key);
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _notification: &NSNotification) {
            self.with_ui(|ui| ui.link.set_desktop_focused(false));
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn window_did_end_live_resize(&self, _notification: &NSNotification) {
            self.with_ui(Ui::report_max_resolution);
        }
    }

    impl Delegate {
        #[unsafe(method(connectClicked:))]
        fn connect_clicked(&self, _sender: Option<&AnyObject>) {
            self.with_ui(Ui::connect_typed);
        }

        #[unsafe(method(connectWithDesktop:))]
        fn connect_with_desktop(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.set_desktop(true);
                ui.connect_typed();
            });
        }

        #[unsafe(method(disconnect:))]
        fn disconnect(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.link.disconnect();
                ui.show_form(None);
            });
        }

        /// The switch in the form.
        #[unsafe(method(desktopSwitched:))]
        fn desktop_switched(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| ui.set_desktop(ui.form.desktop_wanted()));
        }

        /// The menus' items.
        #[unsafe(method(toggleDesktop:))]
        fn toggle_desktop(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.set_desktop(!ui.link.desktop_wanted());
                ui.give_keys_back();
            });
        }

        #[unsafe(method(turnOnDesktop:))]
        fn turn_on_desktop(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| ui.set_desktop(true));
        }

        #[unsafe(method(openRemoteWindow:))]
        fn open_remote_window(&self, _sender: Option<&AnyObject>) {
            self.with_ui(Ui::show_picker);
        }

        #[unsafe(method(pauseSession:))]
        fn pause_session(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.link.pause(false);
                ui.refresh();
            });
        }

        #[unsafe(method(pauseAndLock:))]
        fn pause_and_lock(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.link.pause(true);
                ui.refresh();
            });
        }

        #[unsafe(method(resumeSession:))]
        fn resume_session(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.link.resume();
                ui.refresh();
            });
        }

        #[unsafe(method(maxResolutionChanged:))]
        fn max_resolution_changed(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.report_max_resolution();
                ui.give_keys_back();
            });
        }

        #[unsafe(method(sendClipboard:))]
        fn send_clipboard(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.link.send_clipboard();
                ui.give_keys_back();
            });
        }

        #[unsafe(method(fetchClipboard:))]
        fn fetch_clipboard(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.link.fetch_clipboard();
                ui.give_keys_back();
            });
        }

        #[unsafe(method(clipboardSyncSwitched:))]
        fn clipboard_sync_switched(&self, _sender: Option<&AnyObject>) {
            self.with_ui(|ui| {
                ui.switch_clipboard_sync();
                ui.give_keys_back();
            });
        }

        #[unsafe(method(hostSwitched:))]
        fn host_switched(&self, _sender: Option<&AnyObject>) {
            self.with_ui(Ui::switch_host);
        }
    }
);

impl Delegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Delegate> {
        let this = Self::alloc(mtm).set_ivars(Ivars { ui: OnceCell::new() });
        // SAFETY: NSObject's initialiser.
        unsafe { msg_send![super(this), init] }
    }

    /// Once, when everything is made.
    pub fn set_ui(&self, ui: Ui) -> &Ui {
        if self.ivars().ui.set(ui).is_err() {
            unreachable!("the user interface is set once");
        }
        self.ui().expect("just set")
    }

    pub fn ui(&self) -> Option<&Ui> {
        self.ivars().ui.get()
    }

    fn with_ui(&self, work: impl FnOnce(&Ui)) {
        if let Some(ui) = self.ui() {
            work(ui);
        }
    }
}
