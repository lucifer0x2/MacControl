//! The last picture of a source that then stands still, when the path or the
//! encoder has no room for it at that moment.

use super::*;
use crate::stage::Points;
use macremote_proto::Size;

/// Enough to fill a path that nobody takes anything from in no time.
fn eager() -> Options {
    Options { fixed_bitrate: Some(40_000_000), ..options(VideoMode::Stream) }
}

/// Stops taking video in until the host no longer encodes the view's pictures.
fn fall_behind(session: &Session, view: u16) {
    session.viewer.stall(true);
    let mut last = (session.report(view).encoded, Instant::now());
    session.until("the path is full", |session| {
        let encoded = session.report(view).encoded;
        if encoded != last.0 {
            last = (encoded, Instant::now());
        }
        last.1.elapsed() > Duration::from_millis(500)
    });
}

/// Lets the source draw one more picture and then none, and returns its count.
fn last_change(session: &Session, source: u32) -> u32 {
    session.mac.with(|world| world.source(source).still = true);
    session.until("the source stands still", |session| {
        let drawn = |session: &Session| session.mac.with(|world| world.source(source).pictures);
        let before = drawn(session);
        std::thread::sleep(Duration::from_millis(100));
        drawn(session) == before
    });
    let before = session.mac.with(|world| {
        world.source(source).changes = 1;
        world.source(source).pictures
    });
    session.until("the last change", |session| session.mac.with(|world| world.source(source).pictures) > before);
    before + 1
}

/// Waits for a frame of this very picture.
fn arrives(session: &mut Session, key: ViewKey, count: u32) {
    while session.viewer.frame(key).mark.unwrap().count != count {}
}

#[test]
fn the_last_picture_arrives_once_the_path_is_free() {
    for source in [DISPLAY, LETTER] {
        let mut session = Session::begin(mac(), Views::Required, eager());
        let key = if source == DISPLAY { session.start_desktop(1) } else { session.start_window(source, view(1, 1)) };
        session.viewer.frames(key, 3);
        fall_behind(&session, key.view);
        let last = last_change(&session, source);
        session.viewer.stall(false);
        arrives(&mut session, key, last);
        // And only once: a still source costs nothing.
        let sent = session.report(key.view).frames;
        session.viewer.watch(A_WHILE * 2);
        assert_eq!(session.report(key.view).frames, sent);
        session.end();
    }
}

#[test]
fn a_window_resized_while_the_path_is_behind_is_shown_in_its_new_size() {
    let mut session = Session::begin(mac(), Views::Required, eager());
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 3);
    fall_behind(&session, 1);
    session.mac.with(|world| {
        world.source(LETTER).still = true;
        world.windows.get_mut(&LETTER).unwrap().points = Points { width: 200.0, height: 150.0 };
    });
    // Longer than a capture may go without a picture that is wanted: it is not
    // to blame, and not begun again.
    std::thread::sleep(Duration::from_millis(1_500));
    session.viewer.stall(false);
    let state = loop {
        let state = session.state(key);
        if state.geometry == 1 {
            break state;
        }
    };
    assert_eq!(state.points, Size::new(200, 150).unwrap());
    let frame = loop {
        let frame = session.viewer.frame(key);
        if frame.number >= state.first_frame {
            break frame;
        }
    };
    assert!(frame.number == state.first_frame && frame.size == (400, 300) && frame.keyframe);
    assert_eq!(session.report(1).captures, 1);
    session.end();
}

#[test]
fn a_last_picture_that_the_encoder_drops_is_encoded_again() {
    for mode in MODES {
        for source in [DISPLAY, LETTER] {
            let mut session = Session::with_views(mac(), mode);
            let key =
                if source == DISPLAY { session.start_desktop(1) } else { session.start_window(source, view(1, 1)) };
            session.viewer.frames(key, 3);
            session.mac.with(|world| world.source(source).still = true);
            session.viewer.watch(A_WHILE);
            session.mac.with(|world| world.drops = 3);
            let last = last_change(&session, source);
            arrives(&mut session, key, last);
            session.end();
        }
    }
}

#[test]
fn the_first_picture_in_a_new_size_may_be_dropped_as_well() {
    let mut session = Session::with_views(mac(), VideoMode::FrameStreams);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 3);
    session.mac.with(|world| {
        world.source(LETTER).still = true;
        world.drops = 4;
        world.windows.get_mut(&LETTER).unwrap().points = Points { width: 200.0, height: 150.0 };
    });
    while session.state(key).geometry != 1 {}
    while session.viewer.frame(key).size != (400, 300) {}
    session.end();
}
