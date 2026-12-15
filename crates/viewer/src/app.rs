//! The application: one window with, in its title bar, the status text, the
//! session and clipboard buttons and the maximum-resolution pop-up. It shows a
//! form for the host's address until a host is chosen, and from then on the
//! video, the host's windows to pick from, or that it is paused (see `ui`).
//! Remote windows are programs of their own (see `opener`).

mod chrome;
mod clipboard_menu;
mod connect;
mod connecting;
mod delegate;
mod host_switch;
mod hosting;
mod main_menu;
pub mod offscreen;
mod opener;
mod panel;
mod picker;
mod picker_panel;
mod proxy;
mod pull_down;
mod session_menu;
mod situation;
mod standby;
mod ui;
mod without_desktop;

pub use opener::{LocalWindows, Picked, Problem, WindowOpener};

use crate::display::VideoSink;
use crate::input::VideoView;
use crate::net::Link;
use crate::recent;
use connect::ConnectForm;
use delegate::Delegate;
use main_menu::MainMenu;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_av_foundation::{AVLayerVideoGravityResizeAspect, AVSampleBufferDisplayLayer};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use picker::Picker;
use picker_panel::PickerPanel;
use proxy::UiProxy;
use standby::StandbyView;
use std::sync::Arc;
use ui::Ui;
use without_desktop::{LockedView, WithoutDesktop};

/// How the viewer was started.
pub struct Start {
    /// Connect to this host at once instead of asking.
    pub peer: Option<String>,
    pub remote_command: String,
    pub keep_cursor: bool,
    /// Whether to show the host's desktop, until the user says otherwise.
    pub desktop: bool,
    /// For every host: STUN servers and tuning. Views are the link's to say.
    pub transport: macremote_transport::Options,
}

pub fn run(start: Start) {
    let mtm = MainThreadMarker::new().expect("must start on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);

    let peer = start.peer.clone();
    let delegate = build(mtm, start, Box::new(LocalWindows::new()));
    let ui = delegate.ui().expect("built with it");
    app.setMainMenu(Some(&ui.menu.menu));
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    ui.link.start(Some(Box::new(VideoSink::new(&ui.layer))), Arc::new(ui.proxy.clone()));
    match peer {
        Some(peer) => ui.connect(peer, true),
        None => ui.show_form(None),
    }

    ui.window.center();
    ui.window.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
    app.run();
}

/// Everything the user sees, not yet on screen.
fn build(mtm: MainThreadMarker, start: Start, opener: Box<dyn WindowOpener>) -> Retained<Delegate> {
    let Start { remote_command, keep_cursor, desktop, transport, .. } = start;
    let link = Link::new();
    link.set_desktop(desktop);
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

    let delegate = Delegate::new(mtm);
    let chrome::TopBar { bar, status, popup, clipboard, session } = chrome::top_bar(mtm, &delegate);
    window.addTitlebarAccessoryViewController(&bar);
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let proxy = UiProxy::new(delegate.clone(), mtm);
    let picked = proxy.clone();
    let open = Box::new(move |window: &macremote_proto::WindowInfo| {
        let window = window.clone();
        picked.on_main(move |ui| ui.open_picked(window));
    });
    delegate.set_ui(Ui {
        window,
        view,
        layer,
        form: ConnectForm::new(mtm, &delegate, &recent::load()),
        standby: StandbyView::new(mtm, &delegate),
        without_desktop: WithoutDesktop::new(mtm, &delegate),
        locked: LockedView::new(mtm, &delegate),
        picker: Picker::new(mtm, link.clone(), open),
        panel: PickerPanel::new(mtm),
        face: Default::default(),
        hidden: Default::default(),
        unexplained: Default::default(),
        status,
        popup,
        clipboard,
        session,
        menu: MainMenu::new(mtm, &delegate),
        link,
        opener,
        remote_command,
        transport,
        keep_cursor,
        peer: Default::default(),
        fitted: Default::default(),
        host_busy: Default::default(),
        proxy,
    });
    delegate
}
