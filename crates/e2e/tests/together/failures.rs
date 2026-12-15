//! One view that fails, is slow, or loses its connection, beside another.

use crate::in_every_mode;
use crate::support::screen::{Picture, Screen};
use crate::support::{until, Rig, Setup, Told, Window, LETTER, PAGE};
use macremote_host::stage::Problem;
use macremote_host::synthetic::DISPLAY;
use macremote_proto::StopReason;
use macremote_viewer::net::{Desktop, WindowEnd};
use std::time::Duration;

const NO_ENCODER: Desktop = Desktop::Failed { reason: StopReason::EncoderFailed, again: true };

/// So many more pictures of the same generation and capture.
fn goes_on(screen: &Screen, count: usize) {
    let before = screen.latest().expect("it has a picture");
    let pictures = screen.more(count);
    let same = |picture: &Picture| (picture.key, picture.mark.run) == (before.key, before.mark.run);
    assert!(pictures.iter().all(same), "{before:?} and then {pictures:?}");
}

fn a_second_view_without_an_encoder(setup: Setup) {
    // Desktop beside a window,
    let rig = Rig::connected(setup, false);
    let window = rig.open(LETTER);
    let key = window.ready();
    rig.machine.mac.with(|world| world.encoders_fail = true);
    rig.link.set_desktop(true);
    until("Desktop has failed", || rig.link.desktop() == NO_ENCODER);
    goes_on(&window.screen, 10);
    assert!(rig.desktop.pictures().is_empty());
    rig.machine.mac.with(|world| world.encoders_fail = false);
    // It is tried again by itself.
    let picture = rig.desktop.first_after(None);
    assert!(rig.is_fresh(&picture), "{picture:?}");
    assert_eq!(window.key(), key);
    rig.end();

    // and a window beside Desktop.
    let rig = Rig::connected(setup, true);
    rig.desktop.more(3);
    let key = rig.desktop.latest().unwrap().key;
    rig.machine.mac.with(|world| world.encoders_fail = true);
    let window = rig.open(LETTER);
    assert_eq!(window.ended(), WindowEnd::Stopped(StopReason::EncoderFailed));
    assert!(window.screen.pictures().is_empty());
    goes_on(&rig.desktop, 10);
    assert_eq!(rig.desktop.latest().unwrap().key, key);
    assert_eq!(rig.host().view(0).captures, 1);
    rig.end();
}

in_every_mode!(
    a_second_view_without_an_encoder,
    an_encoder_that_cannot_start_leaves_the_other_view_alone,
    hw_an_encoder_that_cannot_start_leaves_the_other_view_alone
);

fn a_second_view_without_a_capture(setup: Setup) {
    let rig = Rig::connected(setup, true);
    rig.desktop.more(3);
    let desktop = rig.desktop.latest().unwrap().key;
    let cases = [
        (Problem::Failed("it just does not".into()), StopReason::CaptureFailed),
        (Problem::NoPermission, StopReason::NoPermission),
        (Problem::NoSource, StopReason::SourceClosed),
    ];
    for (problem, reason) in cases {
        rig.machine.mac.with(|world| world.source(LETTER).problem = Some(problem));
        let window = rig.open(LETTER);
        assert_eq!(window.ended(), WindowEnd::Stopped(reason));
        assert!(window.screen.pictures().is_empty());
    }
    goes_on(&rig.desktop, 10);
    assert_eq!(rig.desktop.latest().unwrap().key, desktop);

    // The same for Desktop beside a window, where nobody is asked again.
    let window = rig.open(PAGE);
    let key = window.ready();
    rig.desktop_off();
    rig.machine.mac.with(|world| world.source(DISPLAY).problem = Some(Problem::NoPermission));
    rig.link.set_desktop(true);
    let failed = Desktop::Failed { reason: StopReason::NoPermission, again: false };
    until("Desktop has failed", || rig.link.desktop() == failed);
    goes_on(&window.screen, 10);
    // The user has changed the setting there, and switches it on once more.
    rig.machine.mac.with(|world| world.source(DISPLAY).problem = None);
    rig.desktop_on();
    rig.desktop.first_after(desktop);
    assert_eq!(window.key(), key);
    rig.end();
}

in_every_mode!(
    a_second_view_without_a_capture,
    a_capture_that_cannot_start_leaves_the_other_view_alone,
    hw_a_capture_that_cannot_start_leaves_the_other_view_alone
);

fn a_window_whose_capture_is_gone_for_good(setup: Setup) {
    let rig = Rig::connected(setup, false);
    let window = rig.open(LETTER);
    window.ready();
    let shown = window.screen.pictures().len();
    rig.machine.mac.with(|world| {
        world.source(LETTER).problem = Some(Problem::Failed("it just does not".into()));
        world.end_captures(LETTER);
    });
    assert_eq!(window.ended(), WindowEnd::Stopped(StopReason::CaptureFailed), "after a few tries");
    until("its picture is gone", || window.screen.is_clear());
    assert!(window.screen.pictures().len() >= shown);
    rig.no_desktop_ever("after the capture has failed for good");
    assert!(rig.link.connected() && rig.list().len() == 2);
    rig.end();
}

#[test]
#[ignore = "takes six seconds and needs a hardware HEVC encoder and decoder"]
fn hw_a_window_whose_capture_is_gone_for_good_ends_and_desktop_stays_off() {
    crate::support::MODES.into_iter().for_each(|mode| a_window_whose_capture_is_gone_for_good(Setup::hardware(mode)));
}

fn the_connection_is_lost(setup: Setup) {
    let rig = Rig::connected(setup, true);
    let window = rig.open(LETTER);
    window.ready();
    rig.desktop.more(3);
    for round in 1..=3 {
        let before = rig.desktop.latest().unwrap().key;
        let told = rig.told.len();
        // Some attempts in between do not get through.
        *rig.route.refuse.lock().unwrap() = round - 1;
        rig.host().handle.close();
        assert_eq!(window.ended(), WindowEnd::Disconnected);
        let connected = |told: &&Told| matches!(told, Told::Connected(true));
        rig.told.wait("the next connection", |all| all[told..].iter().find(connected).map(|_| ()));
        let picture = rig.desktop.first_after(before);
        assert!(rig.is_fresh(&picture), "{picture:?}");
        rig.desktop.more(3);
        assert_eq!(rig.route.hosts.len() as u32, 1 + round);
    }
    assert_eq!(rig.link.open_windows(), 0, "a window does not come back by itself");
    assert_eq!(rig.machine.mac.with(|world| world.source(LETTER).begun), 1);
    // The old handle means nothing to the new connection, and the list has a new one.
    rig.open(LETTER).ready();
    rig.end();
}

in_every_mode!(
    the_connection_is_lost,
    desktop_comes_back_by_itself_after_a_lost_connection_and_a_window_does_not,
    hw_desktop_comes_back_by_itself_after_a_lost_connection_and_a_window_does_not
);

/// So many pictures a second, over the next second or so.
fn pace(screen: &Screen) -> f64 {
    let pictures = screen.more(30);
    let (first, last) = (pictures[0], pictures[pictures.len() - 1]);
    (pictures.len() - 1) as f64 / (last.at - first.at).as_secs_f64()
}

/// While one screen stands still the other one goes on as fast as before, as far
/// as a busy Mac lets it, and the first comes back.
fn stuck(rate: f64, stands: &Screen, goes: &Screen) {
    // More than are drawn come only while it catches up.
    let usual = pace(goes).min(rate);
    let still = stands.stuck.lock().unwrap();
    let standing = stands.pictures().len();
    let now = pace(goes);
    let shown = stands.pictures().len() - standing;
    drop(still);
    assert!(now > usual / 2.0, "only {now:.0} pictures a second of {usual:.0}");
    assert!(shown <= 1, "it really stands");
    stands.more(10);
}

fn a_slow_screen(setup: Setup) {
    let rig = Rig::connected(setup, true);
    let window: Window = rig.open(LETTER);
    window.ready();
    rig.desktop.more(1);
    let rate = rig.machine.mac.with(|world| world.rate);
    stuck(rate.into(), &window.screen, &rig.desktop);
    stuck(rate.into(), &rig.desktop, &window.screen);

    // One that takes three times as long as there is between two pictures.
    let usual = pace(&rig.desktop).min(rate.into());
    *window.screen.slow.lock().unwrap() = Duration::from_secs(3) / rate;
    let now = pace(&rig.desktop);
    assert!(now > usual / 2.0, "only {now:.0} pictures a second of {usual:.0}");
    rig.end();
}

in_every_mode!(
    a_slow_screen,
    a_screen_that_is_slow_or_stuck_holds_up_no_other,
    hw_a_screen_that_is_slow_or_stuck_holds_up_no_other
);
