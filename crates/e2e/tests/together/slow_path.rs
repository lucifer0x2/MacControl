//! A path that carries less than there is to send. New pictures are then left
//! out, and the last one before everything stands still may be among them.

use crate::in_every_mode;
use crate::support::typist::arrived;
use crate::support::window::pointer;
use crate::support::{until, Rig, Setup, Window, LETTER, MODES};
use macremote_host::session::VideoMode;
use macremote_host::stage::Points;
use macremote_proto::Size;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

const SLOW: u64 = 2_000_000;
/// Drawn pictures are small once they are encoded for real. With this in each
/// frame they need far more than the path carries.
const PADDING: usize = 30_000;
/// With a stream per frame the viewer has the host skip ahead once a frame is
/// late, which frees the path. One of this size alone holds it up for longer.
const LARGE_PADDING: usize = 120_000;
/// Most of a second for each frame.
const HUGE_PADDING: usize = 200_000;

/// Connected over a path that carries less than one window takes.
fn connected(setup: Setup, padding: usize) -> Rig {
    let rig = Rig::new(Setup { path_bps: Some(SLOW), ..setup });
    rig.machine.padding.store(padding, SeqCst);
    rig.link.set_desktop(false);
    rig.connect();
    rig
}

/// A window that stands still now, whose last picture was left out because the
/// path had fallen behind.
fn still_and_behind(setup: Setup) -> (Rig, Window) {
    still_and_behind_with(setup, if setup.mode == VideoMode::FrameStreams { LARGE_PADDING } else { PADDING })
}

fn still_and_behind_with(setup: Setup, padding: usize) -> (Rig, Window) {
    let rig = connected(setup, padding);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    let host = rig.host();
    let keep_still = |still| rig.machine.mac.with(|world| world.source(LETTER).still = still);
    until("the last picture is left out", || {
        keep_still(false);
        let before = host.view(1);
        std::thread::sleep(Duration::from_millis(70));
        keep_still(true);
        // For one that is just being drawn.
        std::thread::sleep(Duration::from_millis(20));
        let now = host.view(1);
        now.skipped > before.skipped && now.skipped - before.skipped == now.pictures - before.pictures
    });
    (rig, window)
}

fn resized_while_behind(setup: Setup) {
    if setup.hardware {
        return [true, false].into_iter().for_each(|by_the_viewer| resized_by(setup, by_the_viewer));
    }
    std::thread::scope(|scope| {
        for by_the_viewer in [true, false] {
            scope.spawn(move || resized_by(setup, by_the_viewer));
        }
    });
}

fn resized_by(setup: Setup, by_the_viewer: bool) {
    let size = if setup.hardware { (700, 500) } else { (130, 170) };
    let (rig, window) = still_and_behind(setup);
    if by_the_viewer {
        window.remote.resize(window.key(), 1, Size::new(size.0, size.1).unwrap());
    } else {
        let points = Points { width: size.0.into(), height: size.1.into() };
        rig.machine.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().points = points);
    }
    let is_it = |points: Size| (points.width(), points.height()) == size;
    until("the viewer hears of the size", || window.state().is_some_and(|state| is_it(state.points)));
    rig.is_up_to_date(&window.screen, LETTER, "resized while the path was behind");
    until("the picture is the one that was spoken of", || window.in_step().is_some());
    let before = arrived(&rig.machine.mac.did(), LETTER).len();
    let sent = window.send(pointer(0.5, 0.5, 0)).expect("the pointer works again");
    until("it arrives", || arrived(&rig.machine.mac.did(), LETTER).len() > before);
    assert_eq!(arrived(&rig.machine.mac.did(), LETTER).last(), Some(&sent));
    rig.end();
}

in_every_mode!(
    resized_while_behind,
    a_window_resized_on_a_slow_path_is_shown_in_its_last_size,
    hw_a_window_resized_on_a_slow_path_is_shown_in_its_last_size
);

/// Real hands answer a moment after the window has its new size, and by then no
/// picture of that may have left yet.
fn answered_while_behind(setup: Setup) {
    // Datagrams of a frame that takes longer than `Timing::give_up_ms` are in vain.
    let padding = if setup.mode == VideoMode::Datagrams { LARGE_PADDING / 2 } else { HUGE_PADDING };
    let (rig, window) = still_and_behind_with(Setup { real_hands: true, ..setup }, padding);
    let sizes = [(1, (700, 500)), (2, (900, 400))];
    for (request, size) in sizes.into_iter().take(if setup.hardware { 2 } else { 1 }) {
        let state = window.resize(request, size);
        let answered = (state.points.width(), state.points.height());
        assert_eq!(answered, size, "the answer says what became of request {request}");
        rig.is_up_to_date(&window.screen, LETTER, "resized while the path was behind");
    }
    rig.end();
}

#[test]
#[ignore = "takes ten seconds, as a frame has to take most of one"]
fn a_resize_on_a_slow_path_is_answered_with_the_size_that_came_of_it() {
    MODES.into_iter().for_each(|mode| answered_while_behind(Setup::fake(mode)));
}

#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_a_resize_on_a_slow_path_is_answered_with_the_size_that_came_of_it() {
    MODES.into_iter().for_each(|mode| answered_while_behind(Setup::hardware(mode)));
}

fn last_picture_while_behind(setup: Setup) {
    for _ in 0..if setup.hardware { 3 } else { 1 } {
        let (rig, window) = still_and_behind(setup);
        rig.is_up_to_date(&window.screen, LETTER, "everything stood still while the path was behind");
        rig.end();
    }
}

in_every_mode!(
    last_picture_while_behind,
    the_last_picture_before_all_is_still_is_shown_on_a_slow_path,
    hw_the_last_picture_before_all_is_still_is_shown_on_a_slow_path
);

/// The path stays slow, and whoever does not need it any more gives it free.
fn toggled_on_a_slow_path(setup: Setup) {
    let rig = connected(setup, PADDING);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    let mut before = None;
    for _ in 0..4 {
        rig.link.set_desktop(true);
        before = rig.desktop.first_after(before).key;
        let stopped = rig.desktop_off();
        until("the picture is gone", || rig.desktop.is_clear());
        let frames = rig.host().view(1).frames;
        until("the window goes on", || rig.host().view(1).frames >= frames + 5);
        assert_eq!(rig.host().view(0), stopped);
    }
    window.screen.more(3);
    rig.end();
}

#[test]
#[ignore = "takes half a minute and needs a hardware HEVC encoder and decoder"]
fn hw_desktop_is_toggled_on_a_slow_path() {
    MODES.into_iter().for_each(|mode| toggled_on_a_slow_path(Setup::hardware(mode)));
}
