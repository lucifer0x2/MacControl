//! A pause ends every view, and only the viewer starts them again.

use super::*;

fn pause(session: &mut Session, lock_screen: bool) -> (bool, bool) {
    session.viewer.send(Message::Pause { lock_screen });
    session.viewer.message("the pause", |_, message| match message {
        Message::Paused { locked, lock_failed, .. } => Some((*locked, *lock_failed)),
        _ => None,
    })
}

fn resumed(session: &mut Session) -> bool {
    session.viewer.message("the end of the pause", |_, message| match message {
        Message::Resumed { locked } => Some(*locked),
        _ => None,
    })
}

#[test]
fn nothing_is_captured_after_a_pause_until_the_viewer_starts_it_again() {
    for mode in MODES {
        let mut session = Session::with_views(mac(), mode);
        let desktop = session.start_desktop(1);
        let window = session.start_window(LETTER, view(1, 1));
        let handle = session.handle(LETTER);
        session.viewer.frames(window, 2);
        session.viewer.frames(desktop, 2);
        assert_eq!(pause(&mut session, false), (false, false));
        assert_eq!(session.mac.with(|world| [DISPLAY, LETTER].map(|source| world.source(source).running)), [0, 0]);
        let before = (session.report(0), session.report(1));
        assert_eq!(before.0.state, ViewState::Stopped(StopReason::Asked));

        // Out of turn, and refused.
        session.ask(view(1, 2), Source::Window(handle));
        assert_eq!(session.stopped(view(1, 2)), StopReason::Asked);
        session.viewer.watch(A_WHILE);
        session.viewer.send(Message::Resume);
        assert!(!resumed(&mut session));
        session.viewer.watch(A_WHILE);
        let after = (session.report(0), session.report(1));
        assert_eq!((after.0.frames, after.1.frames), (before.0.frames, before.1.frames), "{mode:?}");

        let again = session.start_window(LETTER, view(1, 3));
        let first = session.first_frame(again);
        assert!(first.keyframe && first.number == 0);
        assert_eq!(session.report(0).captures, 1, "the desktop was not asked for");
        session.end();
    }
}

#[test]
fn the_viewer_hears_of_the_end_only_once_the_display_is_awake() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    session.start_window(LETTER, view(1, 1));
    assert_eq!(pause(&mut session, true), (true, false), "locked as asked");
    session.mac.with(|world| world.display_awake = false);
    let woken = session.mac.with(|world| world.woken);
    session.viewer.send(Message::Resume);
    session.until("the display is asked to wake", |session| session.mac.with(|world| world.woken) > woken);
    session.viewer.watch(A_WHILE);
    assert!(!session.viewer.log.iter().any(|got| matches!(got, viewer::Got::Message(_, Message::Resumed { .. }))));
    session.mac.with(|world| world.display_awake = true);
    assert!(resumed(&mut session), "still locked");
    let desktop = session.start_desktop(1);
    session.viewer.frames(desktop, 2);
    session.end();
}

#[test]
fn a_lock_that_did_not_work_is_said_and_one_in_the_pause_too() {
    let mac = mac();
    mac.with(|world| world.can_lock = false);
    let mut session = Session::with_views(mac, VideoMode::Stream);
    assert_eq!(pause(&mut session, true), (false, true));
    session.mac.with(|world| world.locked = true);
    session.viewer.message("the lock", |_, message| match message {
        Message::State { locked: true, bitrate_bps: 0 } => Some(()),
        _ => None,
    });
    session.end();
}

#[test]
fn a_session_can_end_in_the_pause() {
    let mut session = Session::with_views(mac(), VideoMode::FrameStreams);
    session.start_desktop(1);
    pause(&mut session, false);
    session.end();
}

#[test]
fn a_short_break_ends_as_soon_as_the_viewer_wants_it_to() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    // The quickest of a few, as the machine may be busy with other tests.
    let quickest = (1..=4).map(|step| {
        assert_eq!(pause(&mut session, false), (false, false));
        std::thread::sleep(Duration::from_millis(step * 60));
        let asked = Instant::now();
        session.viewer.send(Message::Resume);
        resumed(&mut session);
        asked.elapsed()
    });
    let quickest = quickest.min().unwrap();
    assert!(quickest < Duration::from_millis(250), "{quickest:?}");
    session.end();
}
