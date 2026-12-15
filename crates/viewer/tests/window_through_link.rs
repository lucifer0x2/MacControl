//! A picked window all the way: the host is played by the test, over real QUIC,
//! and the window on this Mac is the real program, which decodes real HEVC. What
//! the program makes of a frame is seen from the host's end, where it is
//! confirmed only once the program has answered.

#[path = "views_over_quic/host.rs"]
#[allow(dead_code, reason = "shared with other tests")]
mod host;
mod support;

use host::{loopback, By, Host, Told, Viewer, SOON};
use macremote_proto::video::{FrameInfo, FrameKind};
use macremote_proto::{Control, Message, Name, Size, ViewKey, WindowHandle, WindowInfo, WindowState};
use macremote_transport::Views;
use macremote_viewer::app::{LocalWindows, Picked, WindowOpener};
use macremote_viewer::launch::{Helper, Started};
use macremote_viewer::net::{Listing, WindowEnd};
use std::process::Command;
use std::time::Instant;
use support::Frame;

const FRAMES: usize = 30;

fn opens(viewer: &Viewer) {
    let program = match std::env::var_os("MACREMOTE_WINDOW_APP") {
        Some(app) => Helper::App(app.into()),
        None => Helper::Bare(env!("CARGO_BIN_EXE_macremote-window").into()),
    };
    let points = Size::new(640, 400).unwrap();
    let (app, title) = (Name::new("Test Card"), Name::new("Synthetic"));
    let window = WindowInfo { handle: WindowHandle(9), app, title, points };
    let picked = Picked { window, host: "nowhere".into() };
    LocalWindows::of(program).open(&viewer.link, picked, Box::new(|why| panic!("{why}"))).unwrap();
}

/// The next message that is neither about a size nor about the focus, which the
/// program gets or not as the screen is.
fn hears(host: &Host) -> Message {
    loop {
        match host.hears() {
            Message::View { message, .. } if matches!(*message, Message::MaxResolution { .. }) => {}
            Message::FocusView(_) => {}
            message => return message,
        }
    }
}

fn starts(host: &Host) -> ViewKey {
    let message = hears(host);
    let Message::StartView(start) = message else { panic!("{message:?} instead of a start") };
    let (points, pixels) = (Size::new(640, 400).unwrap(), Size::new(1280, 800).unwrap());
    host.says(Message::ViewStarted { key: start.key, pixels });
    let state = WindowState { geometry: 1, points, pixels, first_frame: 0, control: Control::Allowed, resize: None };
    host.says(Message::WindowState(state).in_view(start.key));
    start.key
}

/// Sends the frames and waits for the program's answer to each. On a busy Mac it
/// can be too late with one; then they start over from the key frame, which is
/// what the link asks for.
fn shows(host: &Host, key: ViewKey, frames: &[Frame]) {
    // As the host's clock would say: a frame that seems late is passed over.
    let started = Instant::now();
    let mut first = 0;
    while !shows_from(host, key, frames, started, first) {
        assert!(started.elapsed() < SOON, "it is never in time");
        first += frames.len() as u32;
    }
}

fn shows_from(host: &Host, key: ViewKey, frames: &[Frame], started: Instant, first: u32) -> bool {
    frames.iter().zip(first..).all(|(frame, number)| {
        let kind = if number == first { FrameKind::Key } else { FrameKind::Delta };
        let capture_us = started.elapsed().as_micros() as u64;
        let info = FrameInfo { number, chain: first, capture_us, kind, confirm: true };
        host.sends(Some(key), info, &frame.parameter_sets, &frame.data, By::OwnStream);
        let answer = hears(host);
        let late = answer == Message::RequestKeyframe.in_view(key);
        assert!(late || answer == Message::Confirm { frame: number }.in_view(key), "{answer:?} to frame {number}");
        !late
    })
}

/// The window's process, which is this one's child when cargo's program is used.
fn child() -> Option<i32> {
    let own = std::process::id().to_string();
    let listed = Command::new("/usr/bin/pgrep").args(["-x", "-P", &own, "macremote-window"]).output().unwrap();
    String::from_utf8(listed.stdout).unwrap().lines().next()?.parse().ok()
}

fn until(what: &str, holds: impl Fn() -> bool) {
    let started = Instant::now();
    while !holds() {
        assert!(started.elapsed() < SOON, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
#[ignore = "opens a window and needs a hardware HEVC encoder"]
fn hw_a_picked_window_is_shown_by_its_program_over_a_lock_and_until_the_connection_ends() {
    let frames = support::encode(1280, 800, FRAMES);
    assert!(frames[1..].iter().all(|frame| frame.parameter_sets.is_empty()), "one key frame, the first");
    let viewer = Viewer::new();
    viewer.link.set_desktop(false);
    let (dial, dialled) = loopback(Views::Offered);
    viewer.link.connect(dial, false);
    let host = dialled.host();
    viewer.waits_for(Told::Connected(true));

    opens(&viewer);
    let first = starts(&host);
    shows(&host, first, &frames);
    let program = child().expect("the window's process");

    // Frames from before the lock that come after it are not answered, and the
    // program stays for what comes when the screen is unlocked.
    host.says(Message::State { locked: true, bitrate_bps: 0 });
    until("the lock has arrived", || viewer.link.window_list().listing == Listing::Locked);
    let late = FrameInfo { number: 30, chain: 0, capture_us: 0, kind: FrameKind::Delta, confirm: true };
    host.sends(Some(first), late, &[], &frames[1].data, By::OwnStream);
    host.says(Message::State { locked: false, bitrate_bps: 0 });
    let second = starts(&host);
    assert!(second.view == first.view && second.generation > first.generation);
    shows(&host, second, &frames);
    assert_eq!(child(), Some(program), "one window throughout");

    // The user quits the program, and the host hears of it.
    until("it takes the request", || Started { pid: program }.application().is_none_or(|app| app.terminate()));
    assert_eq!(hears(&host), Message::StopView(second));
    viewer.waits_for(Told::Ended(WindowEnd::Closed));
    until("the program ends", || child().is_none());

    // Another one ends with the connection.
    opens(&viewer);
    let third = starts(&host);
    shows(&host, third, &frames[..1]);
    assert!(child().is_some());
    host.handle.close();
    until("the program ends with the connection", || child().is_none());
    assert_eq!(viewer.link.open_windows(), 0);
}
