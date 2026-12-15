use super::super::*;
use super::host::{size, started, Host, Shown, Sink, Told, SOON};
use macremote_proto::{Name, StopReason, WindowHandle, WindowInfo};

fn info(handle: u64) -> WindowInfo {
    WindowInfo { handle: WindowHandle(handle), app: Name::new("App"), title: Name::new("T"), points: size(8, 6) }
}

#[test]
fn desktop_comes_back_after_a_pause_in_a_new_generation_with_frames_from_the_first() {
    let mut host = Host::new();
    let link = host.link.clone();
    let (sink, shown) = Sink::new();
    let desktop = link.desktop.clone();
    std::thread::spawn(move || desktop.decode_forever(Some(sink)));
    link.set_desktop_focused(true);
    let first = started(&host.sent.messages());
    host.shows(first, 0);
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Frame(Some(first), 0)));
    host.pauses_and_resumes(false);
    let messages = host.sent.messages();
    let second = started(&messages);
    assert!(second.generation > first.generation);
    assert_eq!(messages[..2], [Message::Pause { lock_screen: false }, Message::Resume]);
    assert_eq!(messages[3..], [Message::FocusView(Some(second))]);
    // `Paused` named a higher frame, which is that of an older generation.
    host.shows(first, 80);
    host.shows(second, 0);
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Cleared));
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Frame(Some(second), 0)));
}

#[test]
fn desktop_stays_off_through_a_pause_and_can_be_switched_during_one() {
    let mut host = Host::new();
    let link = host.link.clone();
    link.set_desktop(false);
    host.sent.messages();
    host.pauses_and_resumes(false);
    assert_eq!(host.sent.messages(), [Message::Pause { lock_screen: false }, Message::Resume]);

    link.pause(false);
    link.set_desktop(true);
    link.list_windows();
    assert_eq!(host.sent.messages(), [Message::Pause { lock_screen: false }], "nothing until the user is back");
    host.says(Message::Paused { first_frame: 0, clipboard_sent: 0, locked: false, lock_failed: false });
    host.waits_for(Told::Standby);
    link.resume();
    let messages = host.sent.messages();
    assert_eq!(messages[0], Message::Resume);
    started(&messages);
}

#[test]
fn the_choice_outlasts_the_connection_and_generations_go_on_rising() {
    let link = Link::new();
    let host = Host::connected_to(&link);
    let first = started(&host.sent.messages());
    link.hang_up();
    assert_eq!((link.session(), link.desktop()), (Session::None, Desktop::Off));
    let host = Host::connected_to(&link);
    let second = started(&host.sent.messages());
    assert!(second.generation > first.generation);
    link.set_desktop(false);
    link.hang_up();
    let host = Host::connected_to(&link);
    assert_eq!(host.sent.messages(), []);
    assert!(!link.desktop_wanted());
}

#[test]
fn the_window_list_goes_with_a_lock_a_pause_and_the_connection() {
    let mut host = Host::new();
    let link = host.link.clone();
    host.is_heard();
    host.sent.messages();
    let listed = |host: &mut Host| {
        link.list_windows();
        assert!(link.window_list().loading);
        let messages = host.sent.messages();
        let [Message::ListWindows { request }] = messages[..] else { panic!("{messages:?}") };
        host.says(Message::Windows { request, locked: false, windows: vec![info(3)] });
        host.waits_for(Told::Views);
        assert_eq!(link.window_list().listing, Listing::Windows(vec![info(3)]));
    };
    listed(&mut host);
    host.locks(true);
    assert_eq!(link.window_list().listing, Listing::Locked);
    host.locks(false);
    assert_eq!(link.window_list(), WindowList::default());
    listed(&mut host);
    host.pauses_and_resumes(false);
    host.sent.messages();
    assert_eq!(link.window_list(), WindowList::default());
    listed(&mut host);
    link.disconnect();
    assert_eq!(link.window_list(), WindowList::default());
    link.list_windows();
    assert_eq!(host.sent.messages(), []);
}

#[test]
fn a_lock_is_told_also_when_the_window_list_had_said_so_already() {
    let mut host = Host::new();
    let link = host.link.clone();
    host.is_heard();
    host.sent.messages();
    link.list_windows();
    let messages = host.sent.messages();
    let [Message::ListWindows { request }] = messages[..] else { panic!("{messages:?}") };
    host.says(Message::Windows { request, locked: true, windows: vec![] });
    host.waits_for(Told::Views);
    assert!(!link.locked());
    host.says(Message::State { locked: true, bitrate_bps: 0 });
    host.waits_for(Told::Views);
    assert!(link.locked());
}

#[test]
fn a_key_that_never_ran_changes_nothing() {
    let mut host = Host::new();
    let link = host.link.clone();
    let key = started(&host.sent.messages());
    for odd in [ViewKey { generation: key.generation + 1, ..key }, ViewKey { view: 7, ..key }] {
        host.says(Message::ViewStarted { key: odd, pixels: size(5, 5) });
        host.shows(odd, 0);
        host.says(Message::ViewStopped { key: odd, reason: StopReason::CaptureFailed });
    }
    host.is_heard();
    assert_eq!(link.desktop(), Desktop::Starting);
    assert_eq!(link.desktop.figures.lock().unwrap().tracker.take_feedback().frames, 0);
    assert_eq!(host.sent.messages(), []);
}
