//! A remote window on this Mac: the program `macremote-window`, an app of its
//! own with one window, so that macOS gives it its own entry in the Dock and in
//! the ⌘Tab switcher. The window opens, and the entry takes on the remote app's
//! name and icon, once the program knows them.

mod blank;
mod demo;
mod fit;
mod gate;
mod hands;
mod identity;
pub(crate) mod keys;
mod menu;
mod menubar;
mod name;
#[doc(hidden)]
pub mod offscreen;
mod orphan;
mod overlay;
mod pause;
mod remote;
mod screen;
mod ui;
mod view;
mod words;

use crate::display::{ShowError, VideoSink};
use crate::helper::{FromWindow, Invitation, Outgoing, Wire};
use demo::Demo;
use dispatch2::{DispatchQueue, MainThreadBound};
use identity::Identity;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSMenuItem, NSMenuItemValidation, NSWindowDelegate};
use objc2_foundation::{ns_string, NSActivityOptions, NSNotification, NSObject, NSObjectProtocol, NSProcessInfo};
use remote::Remote;
use std::sync::Arc;
use std::time::Duration;
use ui::Ui;

/// For the last words of a program that ends, and then for AppKit to end it.
const LAST_WORDS_WITHIN: Duration = Duration::from_millis(500);
const END_WITHIN: Duration = Duration::from_secs(2);

/// Shows the window that the viewer has started this program for, until the user
/// closes it or the viewer does. Opens MacControl if nobody started it for one.
/// Call it before the program has any other thread.
pub fn run() -> Result<(), String> {
    match Invitation::take() {
        Some(invitation) => {
            let remote = Remote::accept(invitation).map_err(|error| format!("no way to MacControl: {error}"))?;
            run_with(remote);
            Ok(())
        }
        None => orphan::open_maccontrol(),
    }
}

/// Shows an empty window that stands for the app the arguments describe, to try
/// out how macOS treats it.
pub fn run_demo(arguments: impl Iterator<Item = String>) -> Result<(), String> {
    run_with(Demo::from_arguments(arguments)?);
    Ok(())
}

/// Where the window learns what it stands for and what it shows.
trait Source: Send + 'static {
    /// The way back, for what the window has to say.
    fn voice(&self) -> Voice;
    /// Runs on a thread of its own. The program ends when this returns.
    fn run(self, window: Handle, sink: VideoSink);
}

/// Says things to the viewer, if there is one. Never waits.
#[derive(Clone, Default)]
struct Voice(Option<Arc<Outgoing>>);

impl Voice {
    fn to(out: Arc<Outgoing>) -> Voice {
        Voice(Some(out))
    }

    fn say(&self, message: FromWindow) {
        if self.0.as_ref().is_some_and(|out| !out.push(message.encode())) {
            eprintln!("macremote-window: MacControl does not answer any more");
            std::process::exit(1);
        }
    }

    fn answer(&self, question: u32, outcome: Result<(), ShowError>) {
        self.say(FromWindow::Answer { question, outcome });
    }

    /// Waits a moment for everything to be sent: the program ends after this.
    fn say_last(&self, message: FromWindow) {
        self.say(message);
        if let Some(out) = &self.0 {
            out.flush(LAST_WORDS_WITHIN);
        }
    }
}

/// The window, for the source's thread.
#[derive(Clone)]
struct Handle(Arc<MainThreadBound<Retained<Delegate>>>);

impl Handle {
    fn on_main(&self, work: impl FnOnce(&Ui) + Send + 'static) {
        let delegate = self.0.clone();
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
            work(&delegate.get(mtm).ivars().ui);
        });
    }
}

struct Ivars {
    ui: Ui,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `Delegate` has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteWindowDelegate"]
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
            self.ivars().ui.leave();
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _notification: &NSNotification) {
            self.ivars().ui.focus(true);
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _notification: &NSNotification) {
            self.ivars().ui.focus(false);
        }

        #[unsafe(method(windowWillStartLiveResize:))]
        fn will_start_live_resize(&self, _notification: &NSNotification) {
            self.ivars().ui.hold_edge();
        }

        /// Also after a zoom or when macOS puts the window beside another.
        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _notification: &NSNotification) {
            let ui = &self.ivars().ui;
            if !ui.window.inLiveResize() {
                ui.resized();
            }
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn did_end_live_resize(&self, _notification: &NSNotification) {
            self.ivars().ui.resized();
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn did_change_backing_properties(&self, _notification: &NSNotification) {
            self.ivars().ui.report_covers();
        }
    }

    unsafe impl NSMenuItemValidation for Delegate {
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            item.action() != Some(sel!(closeOnHost:)) || self.ivars().ui.can_close_on_host()
        }
    }

    impl Delegate {
        /// What `Ui` asks for when something follows from the time alone.
        #[unsafe(method(lookAgain))]
        fn look_again(&self) {
            self.ivars().ui.look_again();
        }

        #[unsafe(method(closeOnHost:))]
        fn close_on_host(&self, _sender: Option<&AnyObject>) {
            self.ivars().ui.close_on_host();
        }
    }
);

impl Delegate {
    /// Hears of the window from now on.
    fn new(ui: Ui) -> Retained<Delegate> {
        let window = ui.window.clone();
        let this = Delegate::alloc(window.mtm()).set_ivars(Ivars { ui });
        // SAFETY: NSObject's initialiser.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(this), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        delegate
    }
}

fn run_with(source: impl Source) {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let delegate = Delegate::new(Ui::new(mtm, source.voice()));
    let sink = VideoSink::new(&delegate.ivars().ui.layer);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let handle = Handle(Arc::new(MainThreadBound::new(delegate.clone(), mtm)));
    std::thread::Builder::new()
        .name("source".into())
        .spawn(move || {
            source.run(handle.clone(), sink);
            handle.on_main(|ui| NSApplication::sharedApplication(ui.window.mtm()).terminate(None));
            std::thread::sleep(END_WITHIN);
            // The main thread hangs. Nobody is there to see the window any more.
            // SAFETY: ends the process without running anything else in it.
            unsafe { libc::_exit(1) };
        })
        .expect("spawn source thread");
    // A window that is covered by others would otherwise make macOS slow the
    // whole program down, and the viewer would take that for a window that hangs.
    let reason = ns_string!("MacControl shows a window of another Mac");
    let options = NSActivityOptions::UserInitiatedAllowingIdleSystemSleep;
    let _awake = NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, reason);
    app.run();
}
