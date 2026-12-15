//! What becomes of an open window when it is gone on the host, the screen is
//! locked, the session paused or the connection lost.

use super::super::*;
use super::host::{size, started, Host, Shown, Told, SOON};
use super::window_tests::{input, open, with_window, HANDLE, KEY_DOWN};
use macremote_proto::{Control, StopReason};

#[test]
fn a_lock_takes_the_window_away_until_the_screen_is_unlocked() {
    // The host stops the window and says it is locked, in either order.
    for stopped_first in [true, false] {
        let (mut host, opened, key) = with_window(Control::Allowed);
        let link = host.link.clone();
        let stop = Message::ViewStopped { key, reason: StopReason::Locked };
        let lock = Message::State { locked: true, bitrate_bps: 0 };
        let (one, other) = if stopped_first { (stop, lock) } else { (lock, stop) };
        host.says(one);
        assert_eq!(opened.hears(), WindowNews::Suspended(Suspension::Locked));
        assert_eq!(opened.shown.recv_timeout(SOON), Ok(Shown::Cleared));
        host.says(other);
        host.shows(key, 9);
        host.is_heard();
        opened.window.set_focused(true);
        opened.window.input(key, input(KEY_DOWN));
        assert_eq!(host.sent.messages(), []);
        assert_eq!(link.open_windows(), 1, "it is still there, without a picture");

        host.locks(true);
        host.locks(false);
        let messages = host.sent.messages();
        let again = started(&messages);
        assert!(again.view == key.view && again.generation > key.generation);
        assert!(matches!(messages[0], Message::StartView(StartView { source: Source::Window(HANDLE), .. })));
        assert_eq!(messages[1..], [Message::FocusView(Some(again))]);
        assert_eq!(opened.hears(), WindowNews::Starting(again), "told once of the lock");
        opened.window.input(again, input(KEY_DOWN));
        assert_eq!(host.sent.messages(), [], "not before the host has looked at the window again");

        host.says(Message::ViewStopped { key: again, reason: StopReason::NotAvailable });
        assert_eq!(opened.hears(), WindowNews::Ended(WindowEnd::Stopped(StopReason::NotAvailable)));
    }
}

#[test]
fn a_locked_host_opens_no_window_and_desktop_is_not_switched_on_by_itself() {
    let link = Link::new();
    link.set_desktop(false);
    let mut host = Host::connected_to(&link);
    host.is_heard();
    host.locks(true);
    assert_eq!(open(&link).err(), Some(NotOpened::Locked));
    assert_eq!((host.sent.messages(), link.desktop()), (vec![], Desktop::Off));
}

#[test]
fn after_a_pause_the_window_waits_for_a_host_that_is_not_locked() {
    for locked in [false, true] {
        let (mut host, opened, key) = with_window(Control::Allowed);
        host.pauses_and_resumes(locked);
        assert_eq!(opened.hears(), WindowNews::Suspended(Suspension::Paused));
        if locked {
            assert_eq!(opened.hears(), WindowNews::Suspended(Suspension::Locked));
            assert_eq!(host.sent.messages(), [Message::Pause { lock_screen: false }, Message::Resume]);
            host.locks(false);
        }
        let again = started(&host.sent.messages());
        assert!(again.generation > key.generation);
        assert_eq!(opened.hears(), WindowNews::Starting(again));
    }
}

#[test]
fn a_window_does_not_outlast_its_connection() {
    let (host, opened, _) = with_window(Control::Allowed);
    let link = host.link.clone();
    link.hang_up();
    assert_eq!(opened.hears(), WindowNews::Ended(WindowEnd::Disconnected));
    assert_eq!(link.open_windows(), 0);
    let next = Host::connected_to(&link);
    opened.window.close();
    opened.window.set_focused(true);
    assert_eq!(next.sent.messages(), [], "its handle means nothing to the next host");
}

#[test]
fn what_is_left_of_an_ended_window_does_nothing_to_those_that_follow() {
    let (mut host, old, key) = with_window(Control::Allowed);
    let link = host.link.clone();
    link.set_desktop(true);
    link.set_desktop_focused(true);
    host.sent.messages();
    host.says(Message::ViewStopped { key, reason: StopReason::SourceClosed });
    host.waits_for(Told::Ended(WindowEnd::Stopped(StopReason::SourceClosed)));
    old.window.set_focused(true);
    old.window.close();
    assert_eq!(host.sent.messages(), [], "Desktop keeps the focus");

    // The first window of the next connection has the same number.
    link.hang_up();
    let mut host = Host::connected_to(&link);
    host.is_heard();
    let new = open(&link).unwrap();
    let again = started(&host.sent.messages()[2..]);
    assert_eq!(again.view, key.view);
    old.window.set_focused(true);
    old.window.set_covered(7, 7);
    old.window.input(again, input(KEY_DOWN));
    old.window.resize(again, 1, size(5, 5));
    old.window.close();
    assert_eq!((host.sent.messages(), link.open_windows()), (vec![], 1));
    new.window.close();
    assert_eq!(host.sent.messages(), [Message::StopView(again)]);
}

#[test]
fn a_window_that_is_gone_on_the_host_ends_with_the_reason() {
    for reason in [StopReason::SourceClosed, StopReason::NotAvailable, StopReason::CaptureFailed] {
        let (mut host, opened, key) = with_window(Control::Allowed);
        host.says(Message::ViewStopped { key: ViewKey { generation: key.generation - 1, ..key }, reason });
        host.says(Message::ViewStopped { key, reason });
        host.waits_for(Told::Ended(WindowEnd::Stopped(reason)));
        assert_eq!(opened.hears(), WindowNews::Ended(WindowEnd::Stopped(reason)));
        assert_eq!(host.link.open_windows(), 0);
        assert_eq!(host.sent.messages(), []);
        assert_eq!(opened.shown.recv_timeout(SOON), Ok(Shown::Cleared));
    }
}
