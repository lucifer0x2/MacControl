//! The viewer's end alone: the test plays the window.

use super::*;
use crate::display::{FrameSink, ShowError};
use macremote_proto::{Control, WindowEvent};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const KEY: ViewKey = ViewKey { view: 1, generation: 4 };
const SOON: Duration = Duration::from_secs(10);

struct Window {
    stream: UnixStream,
    events: Receiver<Event>,
}

impl Window {
    /// A window that is there at once, and the viewer's two handles for it.
    fn open() -> (LocalWindow, WindowSink, Window) {
        Window::open_with(Patience { answer: SOON, ..Patience::USUAL })
    }

    fn open_with(patience: Patience) -> (LocalWindow, WindowSink, Window) {
        let ((line, _), (viewer, stream)) = (Line::new(patience), UnixStream::pair().unwrap());
        let (send, events) = channel();
        stream.set_read_timeout(Some(SOON)).unwrap();
        let window = line.clone();
        std::thread::spawn(move || {
            let say = |event| send.send(event).unwrap();
            let ending = window.talk(viewer, &say);
            window.hang_up(ending.clone());
            say(Event::Closed(ending));
        });
        (LocalWindow(line.clone()), WindowSink::new(line), Window { stream, events })
    }

    fn hears(&mut self) -> ToWindow {
        ToWindow::read(&mut self.stream).unwrap()
    }

    fn says(&mut self, message: FromWindow) {
        std::io::Write::write_all(&mut self.stream, &message.encode()).unwrap();
    }

    fn event(&self) -> Event {
        self.events.recv_timeout(SOON).unwrap()
    }
}

#[test]
fn a_frame_is_shown_once_the_window_says_so() {
    let (_viewer, mut sink, mut window) = Window::open();
    let thread = std::thread::spawn(move || {
        sink.announce(KEY, 12);
        let outcomes = [sink.configure(&[vec![1]]), sink.show(&[2, 3], 99), sink.show(&[4], 100)];
        sink.clear();
        outcomes
    });
    let ToWindow::Configure { question, parameter_sets } = window.hears() else { panic!("the format comes first") };
    assert_eq!(parameter_sets, [[1]]);
    window.says(FromWindow::Answer { question, outcome: Ok(()) });
    let ToWindow::Show { question, label, capture_us, data } = window.hears() else { panic!("then the frame") };
    assert_eq!((label, capture_us, data), (Some((KEY, 12)), 99, vec![2, 3]));
    window.says(FromWindow::Answer { question, outcome: Err(ShowError::RendererFailed) });
    let ToWindow::Show { question, label, .. } = window.hears() else { panic!("then the next") };
    assert_eq!(label, None, "a label is for one frame");
    window.says(FromWindow::Answer { question, outcome: Ok(()) });
    assert!(window.hears() == ToWindow::Clear);
    assert_eq!(thread.join().unwrap(), [Ok(()), Err(ShowError::RendererFailed), Ok(())]);
}

#[test]
fn what_the_window_is_told_comes_in_order() {
    let (viewer, _sink, mut window) = Window::open();
    let points = Size::new(800, 600).unwrap();
    let state =
        WindowState { geometry: 1, points, pixels: points, first_frame: 0, control: Control::Allowed, resize: None };
    viewer.await_picture(KEY);
    viewer.set_state(KEY, state);
    viewer.set_title(Name::new("Draft"));
    viewer.cover(Cover::Stopped(StopReason::Locked));
    let heard = [window.hears(), window.hears(), window.hears(), window.hears()];
    let covered = ToWindow::Cover(Cover::Stopped(StopReason::Locked));
    assert!(heard == [ToWindow::Await(KEY), ToWindow::State(KEY, state), ToWindow::Title(Name::new("Draft")), covered]);
}

#[test]
fn what_the_user_does_comes_out_in_order() {
    let (_viewer, _sink, mut window) = Window::open();
    let input = WindowInput { geometry: 1, event: WindowEvent::Key { code: 0, down: true, flags: 0 } };
    let points = Size::new(640, 480).unwrap();
    window.says(FromWindow::Opened);
    window.says(FromWindow::Focus(true));
    window.says(FromWindow::Input(KEY, input));
    window.says(FromWindow::Resize { key: KEY, request: 1, points });
    window.says(FromWindow::Covers { width: 1280, height: 960 });
    window.says(FromWindow::Closed);
    let expected = [
        Event::Opened,
        Event::Focus(true),
        Event::Input(KEY, input),
        Event::Resize { key: KEY, request: 1, points },
        Event::Covers { width: 1280, height: 960 },
        Event::Closed(Ending::ByUser),
    ];
    assert_eq!(std::array::from_fn(|_| window.event()), expected);
}

#[test]
fn a_window_that_is_gone_is_noticed_at_once_also_by_who_waits_for_it() {
    let (viewer, mut sink, mut window) = Window::open();
    let thread = std::thread::spawn(move || (sink.show(&[1], 1), sink.show(&[2], 2)));
    assert!(matches!(window.hears(), ToWindow::Show { .. }));
    let Window { stream, events } = window;
    drop(stream);
    assert_eq!(events.recv_timeout(SOON), Ok(Event::Closed(Ending::Died)));
    assert_eq!(thread.join().unwrap(), (Err(ShowError::NoAnswer), Err(ShowError::NoAnswer)));
    viewer.set_title(Name::new("nobody hears it"));
    viewer.close();
    assert!(events.recv_timeout(SOON).is_err(), "it closes once");
}

#[test]
fn closing_it_ends_the_line_and_wakes_the_frame_that_waits() {
    let (viewer, mut sink, mut window) = Window::open();
    let thread = std::thread::spawn(move || sink.show(&[1], 1));
    assert!(matches!(window.hears(), ToWindow::Show { .. }));
    drop(viewer);
    assert_eq!(window.event(), Event::Closed(Ending::Asked));
    assert_eq!(thread.join().unwrap(), Err(ShowError::NoAnswer));
    assert!(ToWindow::read(&mut window.stream).is_err(), "the program ends with this");
}

#[test]
fn a_window_that_never_answers_is_given_up() {
    let moment = Duration::from_millis(5);
    let (viewer, mut sink, mut window) =
        Window::open_with(Patience { answer: moment, stuck: 10 * moment, look: moment, ..Patience::USUAL });
    assert_eq!(sink.show(&[1], 1), Err(ShowError::NoAnswer));
    assert_eq!(sink.show(&[2], 2), Err(ShowError::NoAnswer));
    assert!(matches!(window.hears(), ToWindow::Show { capture_us: 1, .. }));
    assert_eq!(window.event(), Event::Closed(Ending::Stuck));
    assert!(ToWindow::read(&mut window.stream).is_err(), "the second frame was never sent");
    drop(viewer);
}

#[test]
fn a_program_that_says_what_it_should_not_is_cut_off() {
    let (_viewer, _sink, mut window) = Window::open();
    window.says(FromWindow::Answer { question: 5, outcome: Ok(()) });
    assert_eq!(window.event(), Event::Closed(Ending::Died));
    let (_viewer, _sink, mut window) = Window::open();
    std::io::Write::write_all(&mut window.stream, &[0, 0, 0, 1, 200]).unwrap();
    assert_eq!(window.event(), Event::Closed(Ending::Died));
}

#[test]
fn without_a_program_there_is_no_window_and_nobody_waits() {
    for program in [None, Some(Helper::Bare("/nonexistent/macremote-window".into()))] {
        let (send, events) = channel();
        let who = Who { title: Name::new("t"), app: Name::new("a"), host: "h".into() };
        let (_viewer, mut sink) = open_with(program, who, move |event| send.send(event).unwrap());
        assert_eq!(sink.show(&[1], 1), Err(ShowError::NoAnswer));
        assert!(matches!(events.recv_timeout(SOON), Ok(Event::Closed(Ending::NotStarted(_)))));
    }
}

/// A program that never comes to the door and does not end by itself. It writes
/// down which process it is.
fn frozen_program() -> (std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let directory = std::env::temp_dir().join(format!("mr-frozen-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let (program, pid) = (directory.join("program"), directory.join("pid"));
    let script = format!("#!/bin/sh\necho $$ > '{0}.new' && mv '{0}.new' '{0}'\nexec /bin/sleep 600\n", pid.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    (program, pid)
}

#[test]
fn a_program_that_does_not_end_with_its_window_is_ended_and_nobody_waits_for_that() {
    let (program, pid) = frozen_program();
    let (send, events) = channel();
    let who = Who { title: Name::new("t"), app: Name::new("a"), host: "h".into() };
    let patience = Patience { leave: Duration::from_millis(50), ..Patience::USUAL };
    let program = Some(Helper::Bare(program));
    let (viewer, _sink) = open_patiently(patience, program, who, move |event| drop(send.send(event)));
    let deadline = std::time::Instant::now() + 2 * SOON;
    let until = |holds: &dyn Fn() -> bool, what: &str| {
        while !holds() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    until(&|| pid.exists(), "it starts");
    let process: i32 = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
    // SAFETY: asks whether there is such a process and does nothing to it.
    let runs = || unsafe { libc::kill(process, 0) } == 0;
    assert!(runs());
    let closed = std::time::Instant::now();
    drop(viewer);
    assert_eq!(events.recv_timeout(SOON), Ok(Event::Closed(Ending::Asked)));
    assert!(closed.elapsed() < Duration::from_secs(1), "{:?}", closed.elapsed());
    until(&|| !runs(), "it is ended");
    std::fs::remove_dir_all(pid.parent().unwrap()).unwrap();
}
