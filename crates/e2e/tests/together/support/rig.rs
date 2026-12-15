//! A viewer and a host on this Mac: the real link, real QUIC and real sessions,
//! between a made-up Mac at one end and a user who is the test at the other.

use super::app::{App, Told};
use super::dial::{Host, Route};
use super::log::{until, Log, SOON};
use super::machine::Machine;
use super::screen::{Picture, Screen};
use super::setup::{own_clipboard, Setup, LETTER, PAGE};
use super::window::Window;
use macremote_host::session::{ViewReport, ViewState};
use macremote_host::synthetic::DISPLAY;
use macremote_proto::{StopReason, WindowHandle, WindowInfo};
use macremote_viewer::net::{Desktop, Link, Listing, NotOpened, OpenWindow, Session, Standby, WindowNews};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DISPLAY_WAKES_WITHIN: Duration = Duration::from_millis(400);

pub struct Rig {
    pub setup: Setup,
    pub machine: Machine,
    pub link: Arc<Link>,
    pub route: Route,
    pub desktop: Screen,
    pub told: Log<Told>,
    /// What the app was to show as its status.
    pub status: Log<String>,
    /// Every screen a window had, with what is needed to look back at it.
    windows: Mutex<Vec<(u32, Screen, Log<WindowNews>)>>,
}

impl Rig {
    /// Nothing is connected yet, and Desktop is on, as in an app that was just
    /// opened.
    pub fn new(setup: Setup) -> Rig {
        own_clipboard();
        let machine = Machine::new(setup.mac(), setup.real_hands);
        let route = Route::new(machine.clone(), &setup);
        let (link, desktop, told) = (Link::new(), Screen::default(), Log::default());
        let status = Log::default();
        let app = App { told: told.clone(), status: status.clone(), link: Arc::downgrade(&link) };
        link.start(Some(desktop.sink(setup.decoder())), Arc::new(app));
        Rig { setup, machine, link, route, desktop, told, status, windows: Mutex::default() }
    }

    /// With Desktop on or off from the start.
    pub fn connected(setup: Setup, desktop: bool) -> Rig {
        let rig = Rig::new(setup);
        rig.link.set_desktop(desktop);
        rig.connect();
        rig
    }

    pub fn connect(&self) {
        let before = self.told.len();
        self.link.connect(self.route.clone(), false);
        self.told.wait("the connection", |told| {
            let told = &told[before..];
            assert!(!told.iter().any(|told| matches!(told, Told::Failed(_) | Told::ViewsMissing)), "{told:?}");
            told.contains(&Told::Connected(true)).then_some(())
        });
    }

    pub fn host(&self) -> Arc<Host> {
        self.route.host()
    }

    pub fn views(&self) -> bool {
        self.link.session() == Session::Views
    }

    /// Asks for the list of windows and waits for it.
    pub fn list(&self) -> Vec<WindowInfo> {
        self.link.list_windows();
        until("the list of windows", || !self.link.window_list().loading);
        match self.link.window_list().listing {
            Listing::Windows(windows) => windows,
            other => panic!("{other:?} instead of a list"),
        }
    }

    pub fn handle(&self, window: u32) -> WindowHandle {
        let title = format!("Window {window}");
        let windows = self.list();
        windows.iter().find(|info| info.title.as_str() == title).expect("the window is offered").handle
    }

    /// Picks a window from the list and opens it.
    pub fn open(&self, window: u32) -> Window {
        self.try_open(window, self.handle(window)).expect("the window opens")
    }

    pub fn try_open(&self, source: u32, handle: WindowHandle) -> Result<Window, NotOpened> {
        let (screen, news) = (Screen::default(), Log::default());
        let (hearing, sink) = (news.clone(), screen.sink(self.setup.decoder()));
        let news_to = Box::new(move |news| hearing.note(news));
        let remote = self.link.open_window(OpenWindow { handle, sink, news: news_to })?;
        self.windows.lock().unwrap().push((source, screen.clone(), news.clone()));
        Ok(Window { source, remote, screen, news })
    }

    /// Switches Desktop off and waits until the viewer has the host's word that
    /// it has stopped. Returns how it stood then.
    pub fn desktop_off(&self) -> ViewReport {
        self.link.set_desktop(false);
        self.desktop_stopped()
    }

    pub fn desktop_stopped(&self) -> ViewReport {
        let host = self.host();
        until("the host stops Desktop", || host.view(0).state == ViewState::Stopped(StopReason::Asked));
        // The link does not say when that word arrives. What the host answers to
        // a later question comes after it.
        self.list();
        host.view(0)
    }

    pub fn desktop_on(&self) {
        self.link.set_desktop(true);
        until("Desktop runs", || self.link.desktop() == Desktop::On);
    }

    pub fn lock(&self, locked: bool) {
        self.machine.mac.with(|world| world.locked = locked);
        until("the viewer hears of the lock", || self.link.locked() == locked);
    }

    /// Takes a break and waits until the host has stopped everything.
    pub fn pause(&self) {
        self.link.pause(false);
        until("the pause", || matches!(self.link.standby(), Standby::On { .. }));
    }

    pub fn resume(&self) {
        self.link.resume();
        until("the host goes on", || self.link.standby() == Standby::Off);
    }

    /// The host's display goes to sleep during the pause.
    pub fn pause_until_the_display_sleeps(&self) {
        self.pause();
        self.machine.mac.with(|world| world.display_awake = false);
    }

    /// Goes on, with a display that wakes when it is asked to, but not at once.
    pub fn resume_and_wake_the_display(&self) {
        let asked = || self.machine.mac.with(|world| world.woken);
        let before = asked();
        self.link.resume();
        until("the display is asked to wake", || asked() > before);
        std::thread::sleep(DISPLAY_WAKES_WITHIN);
        assert_ne!(self.link.standby(), Standby::Off, "there is no display yet");
        self.machine.mac.with(|world| world.display_awake = true);
        until("the host goes on", || self.link.standby() == Standby::Off);
    }

    /// Waits until the screen shows the newest picture that was drawn of the
    /// source. Only where nothing moves any more.
    pub fn is_up_to_date(&self, screen: &Screen, source: u32, when: &str) {
        let newest = || self.machine.mac.with(|world| world.source(source).pictures);
        let shown = || screen.latest().map(|picture| picture.mark.count);
        let started = Instant::now();
        while shown() != Some(newest()) {
            let late = started.elapsed() > SOON;
            assert!(!late, "{when}: {:?} is shown of source {source}, and {} is the newest", shown(), newest());
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Whether a view has begun anew with this picture. That is its first frame,
    /// unless this Mac has so much to do that a later key frame was there first;
    /// the tests with the hardware encoder run one by one.
    pub fn is_fresh(&self, picture: &Picture) -> bool {
        picture.keyframe && (picture.number == 0 || !self.setup.hardware)
    }

    /// Nothing of the display was ever looked at, encoded, sent or shown.
    pub fn no_desktop_ever(&self, when: &str) {
        for host in self.route.hosts.all() {
            assert_eq!(host.monitor.view(0), None, "{when}: the host has started Desktop");
        }
        let (begun, pictures) = self.machine.mac.with(|world| {
            let display = world.source(DISPLAY);
            (display.begun, display.pictures)
        });
        assert_eq!((begun, pictures), (0, 0), "{when}: the display was captured");
        assert_eq!(self.desktop.seen.len(), 0, "{when}: the viewer has shown something as Desktop");
    }

    /// Ends the connection, and looks back at everything that was shown.
    pub fn end(self) {
        self.link.disconnect();
        for host in self.route.hosts.all() {
            assert_eq!(host.ended(), Ok(()), "the session ended well");
        }
        let running = self.machine.mac.with(|world| [DISPLAY, LETTER, PAGE].map(|source| world.source(source).running));
        assert_eq!(running, [0; 3], "every capture has ended");
        assert_eq!(self.link.open_windows(), 0, "every window has ended");
        self.desktop.audit(DISPLAY, &self.machine, &[]);
        for (source, screen, news) in self.windows.lock().unwrap().iter() {
            let state = |news: &WindowNews| match news {
                WindowNews::State(key, state) => Some((*key, *state)),
                _ => None,
            };
            let states: Vec<_> = news.with(|news| news.iter().filter_map(state).collect());
            screen.audit(*source, &self.machine, &states);
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let Rig { setup, link, route, .. } = self;
            let sources =
                self.machine.mac.with(|world| [DISPLAY, LETTER, PAGE].map(|source| world.source(source).clone()));
            eprintln!(
                "{setup:?}\nlink: {:?}, connected {}, {:?}, locked {}, {} windows, Desktop {:?}\nhost: {:?}\nsources: {sources:?}",
                link.session(),
                link.connected(),
                link.standby(),
                link.locked(),
                link.open_windows(),
                link.desktop(),
                route.hosts.all().last().map(|host| host.monitor.views()),
            );
        }
        self.link.disconnect();
    }
}
