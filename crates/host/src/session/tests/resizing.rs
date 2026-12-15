//! A window that changes its size, by itself or because the viewer asks.

use super::viewer::Got;
use super::*;
use crate::stage::Points;
use macremote_proto::{Control, Size, ViewOnly};

fn size(width: u32, height: u32) -> Size {
    Size::new(width, height).unwrap()
}

/// Waits until the host says that the window has another geometry.
fn new_geometry(session: &mut Session, key: ViewKey, number: u32) -> WindowState {
    loop {
        let state = session.state(key);
        if state.geometry == number {
            return state;
        }
    }
}

fn set(session: &Session, width: f64, height: f64) {
    session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().points = Points { width, height });
}

#[test]
fn every_frame_shows_the_size_that_goes_with_its_number() {
    for mode in MODES {
        let mut session = Session::with_views(mac(), mode);
        let key = session.start_window(LETTER, view(1, 1));
        session.viewer.frames(key, 3);
        let mut sizes = vec![(0, (320, 240))];
        // Larger, smaller in the same shape, and another shape.
        for (number, (width, height)) in [(240, 180), (120, 90), (200, 80)].into_iter().enumerate() {
            set(&session, width.into(), height.into());
            let state = new_geometry(&mut session, key, number as u32 + 1);
            assert_eq!((state.points, state.pixels), (size(width, height), size(width * 2, height * 2)));
            assert!(state.first_frame > sizes[number].0);
            sizes.push((state.first_frame, (width * 2, height * 2)));
            while session.viewer.frame(key).number < state.first_frame + 2 {}
        }
        for frame in session.viewer.shown(key) {
            let (first, expected) = *sizes.iter().rev().find(|(first, _)| *first <= frame.number).unwrap();
            assert_eq!(frame.size, expected, "{mode:?}, frame {}", frame.number);
            assert!(frame.keyframe == (frame.number == first), "{mode:?}, frame {}", frame.number);
        }
        assert_eq!(session.report(1).captures, 1, "{mode:?}: the same capture all along");
        session.end();
    }
}

#[test]
fn while_the_window_is_dragged_larger_no_picture_is_sent() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 2);
    for step in 1..=20 {
        set(&session, 160.0 + f64::from(step) * 8.0, 120.0);
        std::thread::sleep(Duration::from_millis(20));
    }
    let state = new_geometry(&mut session, key, 1);
    assert_eq!(state.points, size(320, 120), "only the size it came to");
    while session.viewer.frame(key).number < state.first_frame {}
    let shown = session.viewer.shown(key);
    assert!(shown.iter().all(|frame| [(320, 240), (640, 240)].contains(&frame.size)));
    session.end();
}

#[test]
fn a_request_is_answered_with_the_first_frame_of_the_size_or_with_the_old_one() {
    let mut session = Session::with_views(mac(), VideoMode::FrameStreams);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 2);
    session.viewer.send(Message::ResizeWindow { request: 41, points: size(200, 150) }.in_view(key));
    let state = new_geometry(&mut session, key, 1);
    assert_eq!((state.points, state.resize), (size(200, 150), Some(41)));
    while session.viewer.frame(key).number < state.first_frame {}

    session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().rigid = true);
    session.viewer.send(Message::ResizeWindow { request: 42, points: size(500, 500) }.in_view(key));
    let refused = session.state(key);
    assert_eq!(refused, WindowState { resize: Some(42), ..state });
    session.end();
}

#[test]
fn a_still_window_is_shown_in_its_new_size_as_well() {
    let mac = mac();
    mac.with(|world| world.source(LETTER).still = true);
    let mut session = Session::with_views(mac, VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frame(key);
    set(&session, 240.0, 120.0);
    let state = new_geometry(&mut session, key, 1);
    assert_eq!(state.pixels, size(480, 240));
    let frame = session.viewer.frame(key);
    assert_eq!((frame.number, frame.size, frame.keyframe), (state.first_frame, (480, 240), true));
    session.end();
}

#[test]
fn another_density_gives_the_same_window_another_number_of_pixels() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 2);
    session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().pixels_per_point = 1.0);
    let state = new_geometry(&mut session, key, 1);
    assert_eq!((state.points, state.pixels), (size(160, 120), size(160, 120)));
    while session.viewer.frame(key).size != (160, 120) {}
    session.end();
}

#[test]
fn a_window_that_is_dragged_for_long_keeps_its_view_and_its_capture() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 2);
    for step in 1..=250 {
        set(&session, 160.0 + f64::from(step) * 2.0, 120.0);
        std::thread::sleep(Duration::from_millis(20));
    }
    let state = new_geometry(&mut session, key, 1);
    assert_eq!(state.points, size(660, 120));
    while session.viewer.frame(key).number < state.first_frame {}
    let shown = session.viewer.shown(key);
    assert!(shown.iter().all(|frame| [(320, 240), (1320, 240)].contains(&frame.size)));
    assert_eq!(session.report(1).captures, 1);
    session.end();
}

#[test]
fn a_window_that_is_never_shown_in_the_expected_size_is_given_up_and_not_shown() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 3);
    session.mac.with(|world| world.source(LETTER).misdescribed = true);
    session.viewer.watch(A_WHILE);
    let before = session.report(1).encoded;
    assert_eq!(session.stopped(key), StopReason::CaptureFailed);
    assert_eq!(session.report(1).encoded, before, "nothing wrong was sent in the meantime");
    session.end();
}

/// Keeps every frame in the encoder while `what` happens, and for a while after.
fn while_no_frame_comes_out(session: &mut Session, what: impl FnOnce(&Session)) {
    session.mac.with(|world| world.held_frames = Some(Vec::new()));
    what(session);
    session.viewer.watch(Duration::from_millis(900));
    let held = session.mac.with(|world| world.held_frames.take()).unwrap();
    held.into_iter().for_each(|frame| frame());
}

fn states(session: &Session) -> Vec<WindowState> {
    let states = session.viewer.log.iter().filter_map(|got| match got {
        Got::Message(_, Message::WindowState(state)) => Some(*state),
        _ => None,
    });
    states.collect()
}

#[test]
fn an_answer_waits_for_the_first_frame_of_the_size_that_came_of_it() {
    for mode in MODES {
        let mut session = Session::with_views(mac(), mode);
        let key = session.start_window(LETTER, view(1, 1));
        session.viewer.frames(key, 3);
        // Later than the size has settled.
        session.mac.with(|world| world.resizing_takes = Duration::from_millis(300));
        for (request, (width, height)) in [(1, (200, 150)), (2, (240, 120))] {
            while_no_frame_comes_out(&mut session, |session| {
                session.viewer.send(Message::ResizeWindow { request, points: size(width, height) }.in_view(key));
            });
            session.viewer.frames(key, 3);
            session.viewer.watch(A_WHILE);
            let answers: Vec<_> = states(&session).into_iter().filter(|state| state.resize == Some(request)).collect();
            assert!(!answers.is_empty(), "{mode:?}: request {request} is answered");
            for answer in answers {
                let (is, expected) = ((answer.points, answer.geometry), (size(width, height), request));
                assert_eq!(is, expected, "{mode:?}: the answer to request {request}");
            }
        }
        session.end();
    }
}

#[test]
fn what_is_said_while_a_size_is_on_its_way_goes_with_the_picture_on_screen() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 3);
    session.viewer.watch(A_WHILE);
    let before = states(&session).len();
    let on_screen = |session: &Session, on_screen| {
        session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().on_screen = on_screen)
    };
    while_no_frame_comes_out(&mut session, |session| {
        set(session, 200.0, 150.0);
        std::thread::sleep(Duration::from_millis(400));
        on_screen(session, false);
        std::thread::sleep(Duration::from_millis(150));
        on_screen(session, true);
    });
    let state = new_geometry(&mut session, key, 1);
    let said = states(&session).split_off(before);
    let (old, new) = (size(160, 120), size(200, 150));
    let sizes: Vec<_> = said.iter().map(|state| (state.geometry, state.points, state.first_frame)).collect();
    assert_eq!(sizes, [(0, old, 0), (0, old, 0), (1, new, state.first_frame)], "{said:?}");
    let hidden = Control::ViewOnly(ViewOnly::NotOnScreen);
    let controls: Vec<_> = said.iter().map(|state| state.control).collect();
    assert_eq!(controls, [hidden, Control::Allowed, Control::Allowed]);
    session.end();
}
