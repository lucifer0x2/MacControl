//! The host's screen is locked: windows go, the desktop stays.

use super::*;
use macremote_proto::NoClipboard;

/// Whether a list came, with the word that the screen is locked.
fn locked_list(session: &mut Session) -> (bool, usize) {
    session.viewer.send(Message::ListWindows { request: 900 });
    session.viewer.message("a list", |_, message| match message {
        Message::Windows { request: 900, locked, windows } => Some((*locked, windows.len())),
        _ => None,
    })
}

fn clipboard(session: &mut Session) -> Message {
    session.viewer.send(Message::RequestClipboard);
    session.viewer.message("the clipboard", |_, message| match message {
        Message::Clipboard { .. } | Message::NoClipboard(_) => Some(message.clone()),
        _ => None,
    })
}

fn says_locked(session: &mut Session, wanted: bool) {
    session.viewer.message("the lock", |_, message| match message {
        Message::State { locked, .. } if *locked == wanted => Some(()),
        _ => None,
    });
}

#[test]
fn the_desktop_goes_on_and_windows_end_until_they_are_asked_for_again() {
    for mode in MODES {
        let mut session = Session::with_views(mac(), mode);
        let desktop = session.start_desktop(1);
        let window = session.start_window(LETTER, view(1, 1));
        let handle = session.handle(LETTER);
        session.viewer.frames(window, 2);
        let lists = session.mac.with(|world| world.lists);

        session.mac.with(|world| world.locked = true);
        assert_eq!(session.stopped(window), StopReason::Locked);
        let stopped = session.report(1);
        says_locked(&mut session, true);
        assert_eq!(locked_list(&mut session), (true, 0));
        assert_eq!(session.mac.with(|world| world.lists), lists, "not even looked at");
        session.ask(view(1, 2), Source::Window(handle));
        assert_eq!(session.stopped(view(1, 2)), StopReason::Locked);
        session.viewer.frames(desktop, 5);
        assert_eq!(session.report(1).pictures, stopped.pictures);

        session.mac.with(|world| world.locked = false);
        says_locked(&mut session, false);
        session.viewer.watch(A_WHILE);
        assert_eq!(session.report(1).pictures, stopped.pictures, "nothing comes back by itself");
        let again = session.start_window(LETTER, view(1, 3));
        assert!(session.first_frame(again).keyframe);
        let frames = session.viewer.shown(desktop);
        assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number && !pair[1].keyframe));
        session.end();
    }
}

#[test]
fn without_the_desktop_the_clipboard_is_out_of_reach_behind_the_lock() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let open = clipboard(&mut session);
    assert_eq!(open, Message::NoClipboard(NoClipboard::Nothing), "it is empty");
    session.mac.with(|world| world.locked = true);
    says_locked(&mut session, true);
    assert_eq!(clipboard(&mut session), Message::NoClipboard(NoClipboard::Denied));
    assert_eq!(session.monitor.view(0), None, "the host does not turn the desktop on by itself");
    // With the desktop on it is what it always was.
    let desktop = session.start_desktop(1);
    assert_eq!(clipboard(&mut session), Message::NoClipboard(NoClipboard::Nothing));
    session.stop(desktop);
    assert_eq!(clipboard(&mut session), Message::NoClipboard(NoClipboard::Denied));
    session.mac.with(|world| world.locked = false);
    says_locked(&mut session, false);
    assert_eq!(clipboard(&mut session), Message::NoClipboard(NoClipboard::Nothing));
    session.end();
}

#[test]
fn a_session_that_begins_behind_the_lock_offers_no_window() {
    let mac = mac();
    mac.with(|world| world.locked = true);
    let mut session = Session::with_views(mac, VideoMode::Stream);
    assert_eq!(locked_list(&mut session), (true, 0));
    let desktop = session.start_desktop(1);
    session.viewer.frames(desktop, 2);
    session.mac.with(|world| world.locked = false);
    says_locked(&mut session, false);
    assert_eq!(locked_list(&mut session), (false, 2));
    session.end();
}
