//! What P0 of remote windows rests on: two remote windows are two apps to macOS,
//! each with its own name, and one does not care about the other.

use macremote_proto::Name;
use macremote_viewer::helper::{close_all, open_with, Who};
use macremote_viewer::launch::{Helper, Start, Started};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LONG_ENOUGH: Duration = Duration::from_secs(20);
/// Each part keeps its direction to itself, see `clean`.
const FIRST: &str = "\u{2068}First\u{2069} — \u{2068}nowhere\u{2069}";
const SECOND: &str = "\u{2068}Second\u{2069} — \u{2068}nowhere\u{2069}";
/// Set for a copy of this program that stands in for the viewer.
const VIEWER: &str = "MACREMOTE_TEST_MOVED_VIEWER";
/// The same for one that quits: the program it opens a window with.
const QUITTING: &str = "MACREMOTE_TEST_QUITTING_VIEWER";

/// A helper that ends with the test, whatever the test's fate.
struct Window(Started);

impl Window {
    fn open(helper: &Helper, app: &str) -> Window {
        let arguments = ["--demo", "--title", "Synthetic", "--app", app, "--host", "nowhere"];
        let start = Start { arguments: arguments.map(String::from).to_vec(), ..Start::default() };
        let (send, receive) = mpsc::channel();
        helper.start(&start, move |outcome| send.send(outcome).unwrap());
        Window(receive.recv_timeout(LONG_ENOUGH).expect("macOS answers").expect("it starts"))
    }

    /// What macOS calls it. While anything about an app changes macOS knows of
    /// no such app, for a millisecond or two, which is no answer.
    fn name(&self) -> String {
        let mut name = None;
        until("it has a name", || {
            name = self.0.application().and_then(|application| application.localizedName());
            name.is_some()
        });
        name.unwrap().to_string()
    }

    fn quit(&self) {
        until("it quits when asked", || {
            self.has_ended() || self.0.application().is_some_and(|application| application.terminate())
        });
        until("it has ended", || self.has_ended());
    }

    fn has_ended(&self) -> bool {
        // SAFETY: asks whether there is such a process and does nothing to it.
        unsafe { libc::kill(self.0.pid, 0) != 0 }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if !self.has_ended() {
            // SAFETY: only sends a signal, to the process that was started here.
            unsafe { libc::kill(self.0.pid, libc::SIGKILL) };
        }
    }
}

fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + LONG_ENOUGH;
    while !holds() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The app if its path is in `MACREMOTE_WINDOW_APP`, else cargo's bare program.
fn helper() -> Helper {
    match std::env::var_os("MACREMOTE_WINDOW_APP") {
        Some(app) => Helper::App(app.into()),
        None => Helper::Bare(env!("CARGO_BIN_EXE_macremote-window").into()),
    }
}

#[test]
#[ignore = "opens two windows for a moment, so it needs a user who is logged in"]
fn hw_two_windows_are_two_apps_and_end_one_by_one() {
    let helper = helper();
    let (first, second) = (Window::open(&helper, "First"), Window::open(&helper, "Second"));
    assert_ne!(first.0.pid, second.0.pid);
    until("both have their own name", || first.name() == FIRST && second.name() == SECOND);
    first.quit();
    assert!(!second.has_ended());
    assert_eq!(second.name(), SECOND);
    second.quit();
}

/// The part of the next test that is the viewer: a copy of this program in an
/// app that is moved while it runs.
#[test]
fn moved_viewer() {
    if std::env::var_os(VIEWER).is_some() {
        println!("running");
        std::io::stdin().read_line(&mut String::new()).unwrap();
        let (send, outcome) = mpsc::channel();
        let helper = Helper::find().expect("a helper");
        helper.start(&Start::default(), move |started| send.send(started).unwrap());
        println!("started: {:?}", outcome.recv_timeout(LONG_ENOUGH).unwrap());
    }
}

#[test]
fn a_viewer_that_is_moved_while_it_runs_still_finds_its_helper() {
    let folder = std::env::temp_dir().join(format!("mr-moved-{}", std::process::id()));
    let (before, after) = (folder.join("before"), folder.join("after"));
    std::fs::create_dir_all(before.join("deps")).unwrap();
    let viewer = before.join("deps/viewer");
    std::fs::copy(std::env::current_exe().unwrap(), &viewer).unwrap();
    // The bare program of a build, one level up. It says where it was started.
    let (helper, note) = (before.join("macremote-window"), folder.join("note"));
    std::fs::write(&helper, format!("#!/bin/sh\necho \"$0\" > '{}'\n", note.display())).unwrap();
    std::fs::set_permissions(&helper, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut viewer = Command::new(viewer)
        .args(["--exact", "moved_viewer", "--nocapture"])
        .env(VIEWER, "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(viewer.stdout.take().unwrap()).lines().map(Result::unwrap);
    assert!(said.any(|line| line.ends_with("running")));
    std::fs::rename(&before, &after).unwrap();
    viewer.stdin.take().unwrap().write_all(b"\n").unwrap();
    let outcome = said.find(|line| line.contains("started: ")).expect("it finds one");
    assert!(outcome.contains("Ok("), "{outcome}");
    viewer.wait().unwrap();
    until("the helper has run", || note.exists() && !std::fs::read(&note).unwrap().is_empty());
    let started = std::fs::read_to_string(&note).unwrap();
    assert!(started.contains("/after/"), "{started}");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The part of the next test that is the viewer: the user closes a window and
/// quits right after that.
#[test]
fn quitting_viewer() {
    let Some(program) = std::env::var_os(QUITTING).map(std::path::PathBuf::from) else { return };
    let note = program.with_extension("pid");
    let who = Who { title: Name::new("t"), app: Name::new("a"), host: "h".into() };
    let (window, _sink) = open_with(Some(Helper::Bare(program)), who, |_| {});
    until("the program runs", || std::fs::read(&note).is_ok_and(|pid| pid.ends_with(b"\n")));
    drop(window);
    let quit = Instant::now();
    close_all();
    assert!(quit.elapsed() < Duration::from_secs(1), "{:?}", quit.elapsed());
    std::process::exit(0);
}

#[test]
fn no_program_outlives_a_viewer_that_quits() {
    let folder = std::env::temp_dir().join(format!("mr-quits-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // It never comes to the door, and hears of no end.
    let (program, note) = (folder.join("program"), folder.join("program.pid"));
    std::fs::write(&program, format!("#!/bin/sh\necho $$ > '{}'\nexec /bin/sleep 60\n", note.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let viewer = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "quitting_viewer", "--nocapture"])
        .env(QUITTING, &program)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(viewer.success());
    let process: i32 = std::fs::read_to_string(&note).unwrap().trim().parse().unwrap();
    // SAFETY: asks whether there is such a process and does nothing to it.
    until("it has ended", || unsafe { libc::kill(process, 0) } != 0);
    std::fs::remove_dir_all(&folder).unwrap();
}
