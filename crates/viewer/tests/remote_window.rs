//! The viewer's end of a remote window with the real program at the other end,
//! showing real HEVC. The test stands in for the viewer and for the host.

mod support;

use macremote_proto::{Control, Name, Size, StopReason, ViewKey, ViewOnly, WindowState};
use macremote_viewer::display::{FrameSink, ShowError};
use macremote_viewer::helper::{open_with, Cover, Ending, Event, LocalWindow, Who, WindowSink};
use macremote_viewer::launch::Helper;
use std::io::Read;
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PROGRAM: &str = env!("CARGO_BIN_EXE_macremote-window");
const LONG_ENOUGH: Duration = Duration::from_secs(20);
const FIRST: ViewKey = ViewKey { view: 1, generation: 1 };
const SECOND: ViewKey = ViewKey { view: 1, generation: 2 };

/// The tests tell their windows by being the only ones that have any.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Window {
    window: Option<LocalWindow>,
    sink: WindowSink,
    events: Receiver<Event>,
    _alone: MutexGuard<'static, ()>,
}

impl Window {
    fn open() -> Window {
        let alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (send, events) = channel();
        let who = Who { title: Name::new("Synthetic"), app: Name::new("Test Card"), host: "nowhere".into() };
        let (window, sink) = open_with(Some(program()), who, move |event| drop(send.send(event)));
        Window { window: Some(window), sink, events, _alone: alone }
    }

    fn controls(&self) -> &LocalWindow {
        self.window.as_ref().unwrap()
    }

    /// Waits for an event of this kind and passes over others.
    fn event<T>(&self, what: &str, pick: impl Fn(Event) -> Option<T>) -> T {
        let deadline = Instant::now() + LONG_ENOUGH;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if let Some(found) = pick(self.events.recv_timeout(left).expect(what)) {
                return found;
            }
        }
    }

    fn ending(&self) -> Ending {
        self.event("it ends", |event| if let Event::Closed(ending) = event { Some(ending) } else { None })
    }

    fn opened(&self) {
        self.event("it opens", |event| (event == Event::Opened).then_some(()));
    }

    fn show(&mut self, key: ViewKey, number: u32, frame: &support::Frame) -> Result<(), ShowError> {
        if !frame.parameter_sets.is_empty() {
            self.sink.configure(&frame.parameter_sets)?;
        }
        self.sink.announce(key, number);
        self.sink.show(&frame.data, u64::from(number) * 33_333)
    }
}

/// Cargo's program, or the app if its path is in `MACREMOTE_WINDOW_APP`.
fn program() -> Helper {
    match std::env::var_os("MACREMOTE_WINDOW_APP") {
        Some(app) => Helper::App(app.into()),
        None => Helper::Bare(PROGRAM.into()),
    }
}

/// The window's process. An app is started by macOS, so it is not a child of
/// this one and is known by its path.
fn child() -> Option<String> {
    let path = match program() {
        Helper::App(app) => app.join("Contents/MacOS/macremote-window"),
        _ => PROGRAM.into(),
    };
    let listed = Command::new("/usr/bin/pgrep").arg("-f").arg(format!("^{}$", path.display())).output().unwrap();
    String::from_utf8(listed.stdout).unwrap().lines().next().map(str::to_string)
}

fn signal(name: &str) {
    let pid = child().expect("the window's process");
    assert!(Command::new("/bin/kill").args([name, &pid]).status().unwrap().success());
}

fn is_gone() {
    let deadline = Instant::now() + LONG_ENOUGH;
    while child().is_some() {
        assert!(Instant::now() < deadline, "the program is still there");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn state(width: u32, height: u32, first_frame: u32, control: Control) -> WindowState {
    let points = Size::new(width, height).unwrap();
    let pixels = Size::new(2 * width, 2 * height).unwrap();
    WindowState { geometry: 1, points, pixels, first_frame, control, resize: None }
}

#[test]
#[ignore = "opens a window and needs a hardware HEVC encoder"]
fn hw_frames_are_shown_and_answered_until_the_viewer_closes_the_window() {
    let frames = support::encode(1280, 800, 60);
    let mut window = Window::open();
    window.controls().await_picture(FIRST);
    window.controls().set_state(FIRST, state(640, 400, 0, Control::Allowed));
    let mut slowest = Duration::ZERO;
    for (number, frame) in frames.iter().enumerate() {
        let started = Instant::now();
        assert_eq!(window.show(FIRST, number as u32, frame), Ok(()), "frame {number}");
        if number > 0 {
            slowest = slowest.max(started.elapsed());
        }
    }
    eprintln!("the slowest answer after the first took {slowest:?}");
    window.opened();
    let size = |event| if let Event::Covers { width, height } = event { Some((width, height)) } else { None };
    let mut covers = window.event("its size", size);
    while u32::from(covers.0) * 400 != u32::from(covers.1) * 640 {
        covers = window.event("the host's shape", size);
    }

    // The screen is locked there, and what comes late stays unseen.
    window.controls().cover(Cover::Stopped(StopReason::Locked));
    assert_eq!(window.show(FIRST, 60, &frames[0]), Err(ShowError::NoFormat));
    window.controls().await_picture(SECOND);
    assert_eq!(window.show(FIRST, 61, &frames[0]), Err(ShowError::NoFormat), "from before the lock");
    assert_eq!(window.show(SECOND, 0, &frames[1]), Err(ShowError::NoFormat), "its format went with the cover");
    assert_eq!(window.show(SECOND, 1, &frames[0]), Ok(()));
    window.controls().set_state(SECOND, state(640, 400, 0, Control::ViewOnly(ViewOnly::Menu)));
    window.controls().set_title(Name::new("Another title"));

    window.window = None;
    assert_eq!(window.ending(), Ending::Asked);
    is_gone();
}

#[test]
#[ignore = "opens a window, so it needs a user who is logged in"]
fn hw_a_window_that_is_killed_is_noticed_at_once() {
    let mut window = Window::open();
    window.opened();
    let killed = Instant::now();
    signal("-KILL");
    assert_eq!(window.ending(), Ending::Died);
    assert!(killed.elapsed() < Duration::from_secs(1), "{:?}", killed.elapsed());
    assert_eq!(window.sink.show(&[1], 1), Err(ShowError::NoAnswer));
}

#[test]
#[ignore = "opens a window, so it needs a user who is logged in"]
fn hw_a_user_who_quits_the_app_closes_the_window() {
    let window = Window::open();
    window.opened();
    // What choosing Quit in the Dock does.
    let pid = child().expect("the window's process").parse().unwrap();
    let program = macremote_viewer::launch::Started { pid };
    assert!(program.application().expect("an app").terminate());
    assert_eq!(window.ending(), Ending::ByUser);
    is_gone();
}

#[test]
#[ignore = "opens a window and takes six seconds"]
fn hw_a_window_that_hangs_holds_up_only_its_own_frames_and_is_given_up() {
    let mut window = Window::open();
    window.opened();
    window.controls().await_picture(FIRST);
    // The program has begun to answer, and then stands still.
    assert_eq!(window.sink.show(&[1], 1), Err(ShowError::NoFormat));
    signal("-STOP");
    let asked = Instant::now();
    assert_eq!(window.sink.show(&[2], 2), Err(ShowError::NoAnswer));
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
    let told = Instant::now();
    window.controls().set_title(Name::new("nobody reads it"));
    window.controls().cover(Cover::Paused);
    window.sink.clear();
    assert!(told.elapsed() < Duration::from_millis(50), "{:?}", told.elapsed());
    assert_eq!(window.ending(), Ending::Stuck);
    is_gone();
}

#[test]
#[ignore = "opens a window and takes some seconds"]
fn hw_a_window_that_hangs_while_it_is_closed_is_not_left_behind() {
    let mut window = Window::open();
    window.opened();
    signal("-STOP");
    let closed = Instant::now();
    window.window = None;
    assert_eq!(window.ending(), Ending::Asked);
    assert!(closed.elapsed() < Duration::from_secs(1), "{:?}", closed.elapsed());
    is_gone();
}

/// Starts the program as the viewer would, but with a door of the test's.
fn start_with(socket: &str) -> std::process::Child {
    let token = "0".repeat(64);
    let environment = [("MACREMOTE_WINDOW_SOCKET", socket), ("MACREMOTE_WINDOW_TOKEN", &token)];
    Command::new(PROGRAM).envs(environment).stderr(Stdio::null()).spawn().unwrap()
}

#[test]
#[ignore = "starts an app, so it needs a user who is logged in"]
fn hw_the_program_ends_by_itself_when_it_is_turned_away_and_keeps_no_token() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let directory = std::env::temp_dir().join(format!("mr-door-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("s");
    let listener = UnixListener::bind(&path).unwrap();
    let mut program = start_with(path.to_str().unwrap());
    let (mut stream, _) = listener.accept().unwrap();
    let mut token = [0; 64];
    stream.read_exact(&mut token).unwrap();
    assert_eq!(token, [b'0'; 64]);
    let seen = Command::new("/bin/ps").args(["-wwE", "-p", &program.id().to_string()]).output().unwrap();
    let seen = String::from_utf8_lossy(&seen.stdout);
    assert!(seen.contains("macremote-window") && !seen.contains(&"0".repeat(64)), "the token can be read");
    // The viewer does not take the token.
    drop(stream);
    program.wait().unwrap();

    // And when there is no viewer any more.
    drop(listener);
    assert_eq!(start_with(path.to_str().unwrap()).wait().unwrap().code(), Some(2));
    std::fs::remove_dir_all(&directory).unwrap();
}
