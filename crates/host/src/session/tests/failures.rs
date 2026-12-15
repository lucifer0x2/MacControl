//! A view that cannot go on ends by itself, and no other notices.

use super::*;
use crate::stage::Problem;
use macremote_proto::Feedback;

fn both(mode: VideoMode) -> (Session, ViewKey) {
    let mut session = Session::with_views(mac(), mode);
    let window = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(window, 3);
    (session, window)
}

/// The window has not missed a frame, and goes on.
fn goes_on(session: &mut Session, window: ViewKey) {
    session.viewer.frames(window, 5);
    let frames = session.viewer.shown(window);
    assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number && !pair[1].keyframe));
}

#[test]
fn a_second_encoder_that_fails_leaves_the_first_alone() {
    for mode in MODES {
        let (mut session, window) = both(mode);
        session.mac.with(|world| world.encoders_fail = true);
        session.ask(desktop(1), Source::Desktop);
        assert_eq!(session.stopped(desktop(1)), StopReason::EncoderFailed);
        goes_on(&mut session, window);
        session.mac.with(|world| world.encoders_fail = false);
        let again = session.start_desktop(2);
        session.viewer.frames(again, 2);
        session.end();
    }
}

#[test]
fn a_still_picture_is_enough_to_find_out_about_the_encoder() {
    let mac = mac();
    mac.with(|world| {
        world.encoders_fail = true;
        world.source(DISPLAY).still = true;
    });
    let mut session = Session::with_views(mac, VideoMode::Stream);
    session.ask(desktop(1), Source::Desktop);
    assert_eq!(session.stopped(desktop(1)), StopReason::EncoderFailed);
    session.end();
}

#[test]
fn a_second_capture_that_fails_leaves_the_first_alone() {
    let (mut session, window) = both(VideoMode::FrameStreams);
    let mut generation = 0;
    for (problem, reason) in [
        (Problem::NoPermission, StopReason::NoPermission),
        (Problem::Failed("made up".into()), StopReason::CaptureFailed),
    ] {
        generation += 1;
        session.mac.with(|world| world.source(DISPLAY).problem = Some(problem));
        session.ask(desktop(generation), Source::Desktop);
        assert_eq!(session.stopped(desktop(generation)), reason);
        goes_on(&mut session, window);
    }
    session.end();
}

#[test]
fn a_window_whose_capture_breaks_for_good_is_given_up_and_never_replaced() {
    let (mut session, window) = both(VideoMode::Stream);
    session.mac.with(|world| {
        world.source(LETTER).problem = Some(Problem::Failed("made up".into()));
        world.end_captures(LETTER);
    });
    assert_eq!(session.stopped(window), StopReason::CaptureFailed);
    assert_eq!(session.monitor.view(0), None, "the desktop is no substitute");
    assert_eq!(session.mac.with(|world| world.source(DISPLAY).begun), 0);
    // The session goes on.
    let page = session.start_window(PAGE, view(2, 1));
    session.viewer.frames(page, 2);
    session.end();
}

#[test]
fn a_capture_that_breaks_once_begins_again_in_the_same_generation() {
    let (mut session, window) = both(VideoMode::Stream);
    let desktop = session.start_desktop(1);
    session.viewer.frames(desktop, 2);
    session.mac.with(|world| [DISPLAY, LETTER].map(|source| world.end_captures(source)));
    for key in [desktop, window] {
        while session.viewer.frame(key).mark.unwrap().run != 2 {}
    }
    for key in [desktop, window] {
        let frames = session.viewer.shown(key);
        assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number));
    }
    session.end();
}

#[test]
fn another_display_is_followed_and_only_the_desktop_begins_again() {
    let (mut session, window) = both(VideoMode::Stream);
    let desktop = session.start_desktop(1);
    session.viewer.frames(desktop, 2);
    session.mac.with(|world| (world.display, world.display_id) = ((800, 600), 2));
    let hello = session.viewer.message("the new size", |_, message| match message {
        Message::Hello { width, height, .. } => Some((*width, *height)),
        _ => None,
    });
    assert_eq!(hello, (800, 600));
    while session.viewer.frame(desktop).size != (800, 600) {}
    goes_on(&mut session, window);
    assert_eq!(session.report(1).captures, 1);
    session.end();
}

#[test]
fn what_is_said_about_one_view_leaves_the_other_as_it_is() {
    for mode in MODES {
        let (mut session, window) = both(mode);
        let desktop = session.start_desktop(1);
        session.viewer.frames(desktop, 10);
        session.viewer.frames(window, 10);
        session.viewer.send(Message::RequestKeyframe.in_view(window));
        while !session.viewer.frame(window).keyframe {}
        // As after a loss. It may be answered with a key frame as well.
        let from = session.viewer.frames(window, 10).last().unwrap().number + 1;
        if mode != VideoMode::Stream {
            session.viewer.send(Message::Recover { from }.in_view(window));
            while !matches!(session.viewer.frame(window), Shown { keyframe, recovery, .. } if keyframe || recovery) {}
        }
        // And one that comes after the view it is about has ended.
        session.stop(window);
        session.viewer.send(Message::RequestKeyframe.in_view(window));
        session.viewer.send(Message::Recover { from }.in_view(window));
        session.viewer.frames(desktop, 5);
        let frames = session.viewer.shown(desktop);
        assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number), "{mode:?}");
        assert!(frames[1..].iter().all(|frame| !frame.keyframe && !frame.recovery), "{mode:?}");
        session.end();
    }
}

#[test]
fn a_delay_in_one_view_lowers_the_bitrate_of_all() {
    let (mut session, window) = both(VideoMode::FrameStreams);
    let desktop = session.start_desktop(1);
    session.viewer.send(Message::FocusView(Some(window)));
    session.until("the shares", |session| session.report(0).bitrate_bps < session.report(1).bitrate_bps);
    let before = (session.report(0).bitrate_bps, session.report(1).bitrate_bps);
    let late = |frames| Message::Feedback(Feedback { frames, delay_p50_ms: 400, ..Feedback::default() });
    // Too few frames to mean anything.
    session.viewer.send(late(2).in_view(desktop));
    session.viewer.watch(A_WHILE * 2);
    assert!(session.report(1).bitrate_bps >= before.1);
    session.viewer.send(late(10).in_view(desktop));
    session.until("less for both", |session| {
        session.report(0).bitrate_bps < before.0 && session.report(1).bitrate_bps < before.1
    });
    session.end();
}

#[test]
fn a_window_that_stands_still_from_its_first_picture_is_not_captured_again() {
    let mac = mac();
    mac.with(|world| {
        world.source(LETTER).still = true;
        world.starting_takes = Duration::from_millis(100);
    });
    let mut session = Session::with_views(mac, VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frame(key);
    // Longer than a capture may take for its first picture.
    std::thread::sleep(Duration::from_millis(2_500));
    assert_eq!(session.mac.with(|world| world.source(LETTER).begun), 1, "its first picture came in time");
    session.end();
}
