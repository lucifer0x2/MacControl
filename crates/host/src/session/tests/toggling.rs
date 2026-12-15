//! The desktop turned off and on while a window goes on.

use super::*;
use crate::synthetic::encoder::HeldFrame;
use crate::synthetic::World;

/// What of a report must not change once a view has stopped.
fn counts(report: ViewReport) -> [u64; 5] {
    [report.captures, report.pictures, report.encoded, report.frames, report.bytes]
}

/// Every frame in turn, with a key frame only at the start.
fn unbroken(session: &Session, key: ViewKey) {
    let frames = session.viewer.shown(key);
    assert!(frames[0].number == 0 && frames[0].keyframe);
    assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number && !pair[1].keyframe));
    let marks: Vec<_> = frames.iter().map(|frame| frame.mark.unwrap()).collect();
    assert!(marks.iter().all(|mark| mark.run == 1), "one capture from start to end");
    assert!(marks.windows(2).all(|pair| pair[0].count < pair[1].count));
}

#[test]
fn both_views_run_side_by_side_each_with_its_own_pictures() {
    for mode in MODES {
        let mut session = Session::with_views(mac(), mode);
        let desktop = session.start_desktop(1);
        let window = session.start_window(LETTER, view(1, 1));
        session.viewer.frames(desktop, 10);
        session.viewer.frames(window, 10);
        session.viewer.frames(desktop, 10);
        for (key, source, size) in [(desktop, DISPLAY, SCREEN), (window, LETTER, (320, 240))] {
            let frames = session.viewer.shown(key);
            assert!(frames.iter().all(|frame| frame.mark.unwrap().source == source as u16 && frame.size == size));
            unbroken(&session, key);
        }
        session.end();
    }
}

#[test]
fn the_window_goes_on_unbroken_while_the_desktop_is_toggled_ten_times() {
    for mode in MODES {
        let mut session = Session::with_views(mac(), mode);
        let window = session.start_window(LETTER, view(1, 1));
        session.viewer.send(Message::FocusView(Some(window)));
        for generation in 1..=10 {
            let desktop = session.start_desktop(generation);
            let first = session.first_frame(desktop);
            assert!(first.keyframe && first.number == 0, "{mode:?}: a fresh picture");
            assert_eq!(u32::from(first.mark.unwrap().run), generation, "from a capture of its own");
            session.viewer.frames(desktop, 2);
            session.stop(desktop);

            let stopped = session.report(0);
            assert_eq!(stopped.state, ViewState::Stopped(StopReason::Asked));
            let before = session.report(1);
            session.until("the window goes on", |session| session.report(1).frames >= before.frames + 5);
            assert_eq!(counts(session.report(0)), counts(stopped), "{mode:?}: nothing after the answer");
        }
        session.viewer.frames(window, 1);
        unbroken(&session, window);
        assert_eq!(session.mac.with(|world| (world.source(LETTER).begun, world.source(DISPLAY).begun)), (1, 10));
        session.end();
    }
}

#[test]
fn nothing_late_gets_into_a_newer_generation() {
    const LAST: u32 = 5;
    for mode in MODES {
        let mac = mac();
        // Pictures still come from a capture that was given up.
        mac.with(|world| world.source(DISPLAY).late = 5);
        let mut session = Session::with_views(mac, mode);
        let mut late = Vec::new();
        for generation in 1..=LAST {
            let desktop = session.start_desktop(generation);
            // And frames of the generation before from an encoder that was told
            // to stop.
            late.drain(..).for_each(|frame: HeldFrame| frame());
            session.viewer.frames(desktop, 3);
            session.mac.with(|world| world.held_frames = Some(Vec::new()));
            let held = |world: &mut World| world.held_frames.as_ref().map_or(0, Vec::len);
            session.until("frames that are held", |session| session.mac.with(held) >= 2);
            session.stop(desktop);
            late = session.mac.with(|world| world.held_frames.take()).unwrap();
        }
        for generation in 1..=LAST {
            let frames = session.viewer.shown(desktop(generation));
            assert!(frames.len() >= 3);
            let drawn_by: Vec<u32> = frames.iter().map(|frame| frame.mark.unwrap().run.into()).collect();
            assert!(drawn_by.iter().all(|run| *run == generation), "{mode:?}, {generation}: {drawn_by:?}");
        }
        session.end();
    }
}

#[test]
fn the_focused_view_gets_most_of_the_bitrate_at_once() {
    let fixed = Options { fixed_bitrate: Some(10_000_000), ..options(VideoMode::FrameStreams) };
    let mut session = Session::begin(mac(), Views::Required, fixed);
    let window = session.start_window(LETTER, view(1, 1));
    let shares = |session: &Session| session.monitor.views().iter().map(|view| view.bitrate_bps).collect::<Vec<_>>();
    assert_eq!(shares(&session), [10_000_000]);
    let desktop = session.start_desktop(1);
    session.until("half each", |session| shares(session) == [5_000_000, 5_000_000]);
    session.viewer.send(Message::FocusView(Some(window)));
    session.until("most for the window", |session| shares(session) == [3_000_000, 7_000_000]);
    session.viewer.send(Message::FocusView(Some(desktop)));
    session.until("most for the desktop", |session| shares(session) == [7_000_000, 3_000_000]);
    session.stop(desktop);
    session.until("all for the window", |session| session.report(1).bitrate_bps == 10_000_000);
    session.end();
}

#[test]
fn after_rapid_toggles_the_last_state_asked_for_holds() {
    let mut session = Session::with_views(mac(), VideoMode::FrameStreams);
    let window = session.start_window(LETTER, view(1, 1));
    // Looking the display up takes longer than the user does.
    for generation in 1..=20 {
        session.ask(desktop(generation), Source::Desktop);
        session.viewer.stop(desktop(generation));
    }
    for generation in 1..=20 {
        assert_eq!(session.stopped(desktop(generation)), StopReason::Asked, "each stop has its answer");
    }
    session.until("no capture of the desktop", |session| session.mac.with(|world| world.source(DISPLAY).running) == 0);
    assert!(session.viewer.shown(desktop(20)).is_empty());
    session.ask(desktop(21), Source::Desktop);
    session.viewer.stop(desktop(21));
    session.ask(desktop(22), Source::Desktop);
    session.started(desktop(22));
    session.viewer.frames(desktop(22), 3);
    session.viewer.frames(window, 1);
    unbroken(&session, window);
    session.end();
}

#[test]
fn a_stop_is_always_answered_and_an_old_start_ignored() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    session.stop(desktop(3));
    session.stop(view(7, 1));
    // Generation 3 is over although it never began.
    session.ask(desktop(3), Source::Desktop);
    session.ask(desktop(2), Source::Desktop);
    let running = session.start_desktop(4);
    session.ask(desktop(4), Source::Desktop);
    // A stop of an older generation leaves the newer one alone.
    session.stop(desktop(2));
    session.viewer.frames(running, 5);
    assert_eq!(session.report(0).captures, 1);
    // A newer start ends what runs, also without a stop in between.
    session.ask(desktop(6), Source::Desktop);
    assert_eq!(session.stopped(running), StopReason::Asked);
    session.started(desktop(6));
    session.viewer.frames(desktop(6), 2);
    // A stop of a generation that is yet to come ends this one too.
    session.stop(desktop(9));
    assert_eq!(session.report(0).state, ViewState::Stopped(StopReason::Asked));
    session.end();
}

#[test]
fn no_frame_follows_the_answer_on_the_ordered_stream() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let window = session.start_window(LETTER, view(1, 1));
    for generation in 1..=5 {
        let desktop = session.start_desktop(generation);
        session.viewer.frames(desktop, 2);
        session.stop(desktop);
        let before = session.viewer.shown(desktop).len();
        session.viewer.frames(window, 5);
        assert_eq!(session.viewer.shown(desktop).len(), before);
    }
    session.end();
}

#[test]
fn nothing_changes_while_the_viewer_is_in_another_app() {
    let fixed = Options { fixed_bitrate: Some(10_000_000), ..options(VideoMode::FrameStreams) };
    let mac = mac();
    mac.with(|world| world.display = (1600, 1000));
    let mut session = Session::begin(mac, Views::Required, fixed);
    let window = session.start_window(LETTER, view(1, 1));
    let desktop = session.start_desktop(1);
    session.viewer.send(Message::FocusView(Some(window)));
    session.until("the size for its share", |session| {
        session.report(0).bitrate_bps == 3_000_000 && session.viewer.handle.report().rtt > Duration::ZERO
    });
    session.viewer.watch(Duration::from_millis(1_500));
    let keys = |session: &Session| session.viewer.shown(desktop).iter().filter(|frame| frame.keyframe).count();
    let before = keys(&session);
    for _ in 0..2 {
        session.viewer.send(Message::FocusView(None));
        session.viewer.watch(Duration::from_millis(1_300));
        assert_eq!((session.report(0).bitrate_bps, session.report(1).bitrate_bps), (3_000_000, 7_000_000));
        session.viewer.send(Message::FocusView(Some(window)));
        session.viewer.watch(Duration::from_millis(1_300));
    }
    assert_eq!(keys(&session), before, "no new size, so no key frame");
    session.end();
}
