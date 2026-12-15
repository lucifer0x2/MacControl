//! The program that shows a window on the user's Mac, in a whole session: what
//! the real host sends goes through the real link into `macremote-window`, which
//! decodes it and answers every frame.

use crate::support::{until, Log, Rig, Setup, Told, LETTER, MODES, SOON};
use macremote_host::session::ViewState;
use macremote_proto::{Name, StopReason, ViewKey};
use macremote_viewer::app::{LocalWindows, Picked, WindowOpener};
use macremote_viewer::display::{FrameSink, ShowError};
use macremote_viewer::helper::{self, Ending, Event, Who, WindowSink};
use macremote_viewer::launch::{Helper, Started};
use macremote_viewer::net::{Desktop, OpenWindow, WindowEnd, WindowNews};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};

/// The window's process: the one child of this one.
fn child() -> Option<i32> {
    let own = std::process::id().to_string();
    let listed = Command::new("/usr/bin/pgrep").args(["-x", "-P", &own, "macremote-window"]).output().unwrap();
    String::from_utf8(listed.stdout).unwrap().lines().next()?.parse().ok()
}

/// The tests tell their windows by being the only ones that have any.
fn alone() -> MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Where cargo puts the programs of the workspace: some folders above the
/// tests, how many depends on its version.
fn program() -> Helper {
    let test = std::env::current_exe().unwrap();
    let mut programs = test.ancestors().skip(1).take(6).map(|folder| folder.join("macremote-window"));
    Helper::Bare(programs.find(|program| program.is_file()).expect("build it first: cargo build -p macremote-viewer"))
}

fn opens(rig: &Rig) -> i32 {
    let window = rig.list().into_iter().find(|info| info.title.as_str() == format!("Window {LETTER}")).unwrap();
    let picked = Picked { window, host: "nowhere".into() };
    LocalWindows::of(program()).open(&rig.link, picked, Box::new(|why| panic!("{why}"))).unwrap();
    until("the program starts", || child().is_some());
    child().unwrap()
}

/// Hands everything on to the program, and notes what it answers.
struct Asking {
    program: WindowSink,
    answers: Log<Result<(), ShowError>>,
}

impl FrameSink for Asking {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.program.configure(parameter_sets)
    }
    fn announce(&mut self, key: ViewKey, number: u32) {
        self.program.announce(key, number);
    }
    fn show(&mut self, data: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let answer = self.program.show(data, capture_us);
        self.answers.note(answer);
        answer
    }
    fn clear(&mut self) {
        self.program.clear();
    }
}

#[test]
#[ignore = "opens a window and needs a hardware HEVC encoder"]
fn hw_the_program_of_a_window_answers_that_it_shows_every_frame() {
    let _alone = alone();
    for mode in MODES {
        let rig = Rig::connected(Setup::hardware(mode), true);
        let (ending, ended) = std::sync::mpsc::channel();
        let who = Who { title: Name::new("Window"), app: Name::new("Synthetic"), host: "nowhere".into() };
        let (local, sink) = helper::open_with(Some(program()), who, move |event| {
            if let Event::Closed(how) = event {
                let _ = ending.send(how);
            }
        });
        let answers = Log::default();
        let sink = Box::new(Asking { program: sink, answers: answers.clone() });
        let local = Arc::new(local);
        let window = local.clone();
        let news = Box::new(move |news| match news {
            WindowNews::Starting(key) => window.await_picture(key),
            WindowNews::State(key, state) => window.set_state(key, state),
            WindowNews::Ended(_) => window.close(),
            _ => {}
        });
        let remote = rig.link.open_window(OpenWindow { handle: rig.handle(LETTER), sink, news }).unwrap();
        answers.wait("two seconds of pictures", |answers| (answers.len() >= 120).then_some(()));
        rig.desktop.more(10);
        let refused: Vec<_> = answers.all().into_iter().filter(Result::is_err).collect();
        assert!(refused.is_empty(), "{mode:?}: {} of {} refused: {refused:?}", refused.len(), answers.len());
        remote.close();
        assert_eq!(ended.recv_timeout(SOON), Ok(Ending::Asked));
        until("the program ends", || child().is_none());
        rig.end();
    }
}

/// With Desktop off the status is about the window: it says how many frames a
/// second the program has taken, and whether any was lost.
fn shows_pictures(rig: &Rig) {
    let before = rig.status.len();
    let fluent = |text: &&String| {
        let mut parts = text.strip_prefix("Window ").into_iter().flat_map(|text| text.split(" · "));
        let rate = parts.nth(1).and_then(|part| part.strip_suffix(" fps")?.parse::<u32>().ok());
        rate.is_some_and(|rate| rate >= 40) && !text.contains("lost")
    };
    let text = rig.status.wait("a window that updates", |status| status[before..].iter().find(fluent).cloned());
    println!("{:?}: {text}", rig.setup.mode);
}

#[test]
#[ignore = "opens a window and needs a hardware HEVC encoder"]
fn hw_the_program_of_a_window_shows_it_and_ends_with_it() {
    let _alone = alone();
    for mode in MODES {
        let rig = Rig::connected(Setup::hardware(mode), false);
        let program = opens(&rig);
        shows_pictures(&rig);
        let host = rig.host();
        let view = host.view(1);
        assert_eq!((view.state, view.captures), (ViewState::Running, 1));

        // Desktop comes and goes, and the program does not notice.
        rig.desktop_on();
        rig.desktop.more(10);
        rig.desktop_off();
        shows_pictures(&rig);
        assert_eq!((host.view(1).generation, child()), (view.generation, Some(program)));

        // The same window stays through a lock and a break.
        rig.lock(true);
        until("it stops", || host.view(1).state == ViewState::Stopped(StopReason::Locked));
        rig.lock(false);
        shows_pictures(&rig);
        rig.pause();
        rig.resume();
        shows_pictures(&rig);
        assert_eq!(child(), Some(program));

        // The user quits it.
        let frames = host.view(1).frames;
        assert!(frames > 60, "{frames} frames");
        assert!(Started { pid: program }.application().expect("an app").terminate());
        rig.told.wait("the end", |told| told.contains(&Told::WindowEnded(WindowEnd::Closed)).then_some(()));
        until("the program ends", || child().is_none());
        until("the host stops", || host.view(1).state == ViewState::Stopped(StopReason::Asked));
        assert!(rig.link.connected() && rig.link.desktop() == Desktop::Off);
        assert!(rig.machine.mac.with(|world| world.windows[&LETTER].on_screen), "the source stays");

        // Another one ends when the source closes, and the session goes on.
        opens(&rig);
        shows_pictures(&rig);
        rig.machine.mac.with(|world| world.windows.remove(&LETTER));
        let closed = Told::WindowEnded(WindowEnd::Stopped(StopReason::SourceClosed));
        rig.told.wait("the end", |told| told.contains(&closed).then_some(()));
        until("the program ends", || child().is_none());
        assert_eq!((rig.list().len(), rig.route.hosts.len()), (1, 1));
        rig.end();
    }
}
