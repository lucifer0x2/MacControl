//! Whole sessions over real QUIC on 127.0.0.1, with a made-up Mac at one end
//! (`crate::synthetic`) and a viewer that does what it is told at the other.
//! The encoder is a fake one, except in `hw_tests`.

mod behind;
mod bounds;
mod failures;
mod focus;
mod hw_tests;
mod locked;
mod menus;
mod one_picture;
mod resizing;
mod standby;
mod toggling;
mod viewer;
mod window_only;

use super::{run_on, Monitor, Options, VideoMode, ViewReport, ViewState};
use crate::synthetic::{SyntheticMac, Window, DISPLAY};
use macremote_proto::{
    MaxRes, Message, Source, StartView, StopReason, ViewKey, WindowHandle, WindowInfo, WindowState, VIEWS_SINCE,
};
use macremote_transport::{loopback, Connection, Options as Transport, Views};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use viewer::{Shown, Viewer, SOON};

const SCREEN: (u32, u32) = (640, 400);
/// The numbers of two windows of the made-up Mac. The viewer calls its views of
/// them 1 and 2.
const LETTER: u32 = 11;
const PAGE: u32 = 12;
const MODES: [VideoMode; 3] = [VideoMode::Stream, VideoMode::Datagrams, VideoMode::FrameStreams];
/// Long enough to see whether something goes on that should not.
const A_WHILE: Duration = Duration::from_millis(300);

fn desktop(generation: u32) -> ViewKey {
    ViewKey { view: 0, generation }
}

fn view(view: u16, generation: u32) -> ViewKey {
    ViewKey { view, generation }
}

/// A host with a viewer connected to it.
struct Session {
    mac: SyntheticMac,
    monitor: Arc<Monitor>,
    viewer: Viewer,
    host: Option<JoinHandle<Result<(), String>>>,
}

fn options(video: VideoMode) -> Options {
    Options { chroma_444: false, fixed_bitrate: None, verbose: false, video }
}

/// A pasteboard that nobody else uses.
fn board() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    format!("dev.macremote.test.session.{}.{}", std::process::id(), COUNT.fetch_add(1, Relaxed))
}

/// A Mac with two windows. 30 pictures a second are enough to see them move.
fn mac() -> SyntheticMac {
    let mac = SyntheticMac::new(SCREEN, &board()).with_fake_encoder();
    mac.with(|world| {
        world.rate = 30;
        world.windows.insert(LETTER, Window::new(160.0, 120.0));
        world.windows.insert(PAGE, Window::new(200.0, 100.0));
    });
    mac
}

fn connect(viewer: Views) -> (Connection, Connection) {
    let with = |views| Transport { views, ..Transport::default() };
    let (viewer, host) = loopback::connect(&with(viewer), &with(Views::Offered));
    (viewer.unwrap(), host.unwrap())
}

impl Session {
    fn begin(mac: SyntheticMac, views: Views, options: Options) -> Session {
        let (viewer, host) = connect(views);
        let monitor = Arc::new(Monitor::default());
        let (stage, reading) = (Arc::new(mac.clone()), monitor.clone());
        let host = std::thread::spawn(move || run_on(stage, host, options, reading));
        Session { mac, monitor, viewer: Viewer::new(viewer, options.video), host: Some(host) }
    }

    /// With views, and the host's first word taken in.
    fn with_views(mac: SyntheticMac, video: VideoMode) -> Session {
        let screen = mac.with(|world| world.display);
        let mut session = Session::begin(mac, Views::Required, options(video));
        let hello = session.viewer.message("hello", |_, message| match message {
            Message::Hello { version, width, height, .. } => Some((*version, (*width, *height))),
            _ => None,
        });
        assert_eq!(hello, (VIEWS_SINCE, screen));
        session
    }

    fn windows(&mut self) -> Vec<WindowInfo> {
        static REQUESTS: AtomicU32 = AtomicU32::new(1);
        let asked = REQUESTS.fetch_add(1, Relaxed);
        self.viewer.send(Message::ListWindows { request: asked });
        self.viewer.message("the windows", |_, message| match message {
            Message::Windows { request, windows, .. } if *request == asked => Some(windows.clone()),
            _ => None,
        })
    }

    fn handle(&mut self, window: u32) -> WindowHandle {
        let title = format!("Window {window}");
        let windows = self.windows();
        windows.iter().find(|info| info.title.as_str() == title).expect("the window is offered").handle
    }

    fn ask(&self, key: ViewKey, source: Source) {
        self.viewer.start(StartView { key, source, cap: MaxRes::Native, view_width: 0, view_height: 0 });
    }

    fn start_desktop(&mut self, generation: u32) -> ViewKey {
        self.ask(desktop(generation), Source::Desktop);
        self.started(desktop(generation));
        desktop(generation)
    }

    fn start_window(&mut self, window: u32, key: ViewKey) -> ViewKey {
        let handle = self.handle(window);
        self.ask(key, Source::Window(handle));
        self.started(key);
        key
    }

    fn started(&mut self, wanted: ViewKey) {
        self.viewer.message(&format!("the start of {wanted}"), |_, message| match message {
            Message::ViewStarted { key, .. } if *key == wanted => Some(()),
            Message::ViewStopped { key, reason } if *key == wanted => panic!("{key} stopped: {reason:?}"),
            _ => None,
        });
    }

    /// The first frame the view has shown. Outside the ordered stream it can come
    /// before the host's word that the view has started.
    fn first_frame(&mut self, key: ViewKey) -> Shown {
        if self.viewer.shown(key).is_empty() {
            self.viewer.frame(key);
        }
        self.viewer.shown(key)[0].clone()
    }

    fn stopped(&mut self, wanted: ViewKey) -> StopReason {
        self.viewer.message(&format!("the stop of {wanted}"), |_, message| match message {
            Message::ViewStopped { key, reason } if *key == wanted => Some(*reason),
            _ => None,
        })
    }

    fn stop(&mut self, key: ViewKey) {
        self.viewer.stop(key);
        assert_eq!(self.stopped(key), StopReason::Asked);
    }

    /// The next thing the host says about how a window stands.
    fn state(&mut self, wanted: ViewKey) -> WindowState {
        self.viewer.message(&format!("the state of {wanted}"), |key, message| match message {
            Message::WindowState(state) if key == Some(wanted) => Some(*state),
            _ => None,
        })
    }

    fn report(&self, view: u16) -> ViewReport {
        self.monitor.view(view).expect("the view was started")
    }

    /// Waits for something that shows only on this side.
    fn until(&self, what: &str, mut is_so: impl FnMut(&Session) -> bool) {
        let deadline = Instant::now() + SOON;
        while !is_so(self) {
            assert!(Instant::now() < deadline, "{what}: not in time");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Ends the connection from the viewer's side, and checks that the host
    /// takes it well.
    fn end(mut self) {
        self.viewer.handle.close();
        let host = self.host.take().unwrap();
        host.join().expect("the host did not panic").expect("the session ended well");
        let running = self.mac.with(|world| [DISPLAY, LETTER, PAGE].map(|source| world.source(source).running));
        assert_eq!(running, [0; 3], "every capture has ended");
    }
}
