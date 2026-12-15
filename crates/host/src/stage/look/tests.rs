use super::*;
use crate::session::settling::Settling;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn a_number_that_no_window_has_is_gone() {
    let pid = std::process::id() as i32;
    let started = Mac::new().started(pid).unwrap();
    // 0 stands for no window at all.
    for window in [0, u32::MAX] {
        assert_eq!(at(&Identity { window, pid, started }), Seen::Gone);
    }
}

/// `examples/test_windows` with its two windows.
struct TestApp {
    app: Child,
    input: Option<ChildStdin>,
    /// It reports what its windows get, and ends if nobody can hear that.
    _output: BufReader<ChildStdout>,
    windows: [Identity; 2],
}

impl TestApp {
    fn start() -> TestApp {
        let tests = std::env::current_exe().unwrap();
        let program = tests.parent().and_then(|deps| deps.parent()).unwrap().join("examples/test_windows");
        let mut app = Command::new(program)
            .arg("apart")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("cargo build -p macremote-host --example test_windows");
        let (mut output, mut first) = (BufReader::new(app.stdout.take().unwrap()), String::new());
        output.read_line(&mut first).unwrap();
        let numbers: Vec<u32> = first.split_whitespace().filter_map(|word| word.parse().ok()).collect();
        let (pid, started) = (app.id() as i32, Mac::new().started(app.id() as i32).unwrap());
        let windows = [1, 2].map(|index| Identity { window: numbers[index], pid, started });
        TestApp { input: app.stdin.take(), _output: output, app, windows }
    }

    fn tell(&mut self, command: &str) {
        writeln!(self.input.as_mut().unwrap(), "{command}").unwrap();
    }

    fn end(&mut self) {
        self.input = None;
        self.app.wait().unwrap();
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.end();
    }
}

fn wait_for(window: &Identity, what: &str, is_it: impl Fn(Seen) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !is_it(at(window)) {
        assert!(Instant::now() < deadline, "{what}: {:?}", at(window));
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
#[ignore = "opens two windows of its own for a moment"]
fn hw_a_minimised_or_closed_window_is_off_the_screen_and_gone_with_its_app() {
    let mut test = TestApp::start();
    let [first, second] = test.windows;
    wait_for(&first, "open", |seen| matches!(seen, Seen::OnScreen(size) if size.width > 400.0));
    let Seen::OnScreen(size) = at(&first) else { panic!("open just now") };

    // As often as the session looks, and without a picture of any other size.
    let (mut settling, began, mut sizes) = (Settling::new(size), Instant::now(), 0);
    test.tell("minimise 1");
    while let Seen::OnScreen(now) = at(&first) {
        sizes += u32::from(!now.is_about(size));
        assert_eq!(settling.look(began.elapsed().as_millis() as u64, now, false), None);
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("minimised after {:?}, seen in another size {sizes} times", began.elapsed());
    assert_eq!(at(&first), Seen::OffScreen);

    test.tell("close 2");
    wait_for(&second, "closed and kept by its app", |seen| seen == Seen::OffScreen);
    test.end();
    for window in [first, second] {
        assert_eq!(at(&window), Seen::Gone);
    }
}
