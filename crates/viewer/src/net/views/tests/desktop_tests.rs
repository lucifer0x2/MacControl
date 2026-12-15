use super::super::super::tests::connect;
use super::super::*;
use super::host::{size, started, Host, Shown, Sink, Told, SOON};
use macremote_proto::{buttons, MaxRes, StopReason, PROTOCOL_VERSION, VIEWS_SINCE};
use std::time::Duration;

const MOVE: InputEvent = InputEvent::Pointer { x: 0.5, y: 0.5, buttons: 0, clicks: 0 };
const PRESS: InputEvent = InputEvent::Pointer { x: 0.5, y: 0.5, buttons: buttons::LEFT, clicks: 1 };

/// Runs Desktop's decoder into this sink.
fn decodes(link: &Link, sink: Box<Sink>) {
    let desktop = link.desktop.clone();
    std::thread::spawn(move || desktop.decode_forever(Some(sink)));
}

#[test]
fn a_connection_starts_with_desktop_only_if_it_is_wanted() {
    let host = Host::new();
    let messages = host.sent.messages();
    let key = started(&messages);
    assert!(key.is_desktop() && messages.len() == 1, "{messages:?}");
    assert_eq!(host.link.desktop(), Desktop::Starting);

    let link = Link::new();
    link.set_desktop(false);
    let mut host = Host::connected_to(&link);
    host.is_heard();
    link.set_desktop_focused(true);
    link.desktop_input(PRESS);
    link.tick(&Silent);
    assert_eq!(host.sent.messages(), []);
    assert_eq!(link.desktop(), Desktop::Off);
}

struct Silent;

impl Ui for Silent {
    fn hello(&self, _width: u32, _height: u32) {}
    fn status(&self, _text: String) {}
    fn connected(&self, _connected: bool) {}
    fn failed(&self, _error: String) {}
    fn sign_in(&self, _url: &str) {}
}

#[test]
fn ten_rapid_toggles_end_as_asked_for_last_and_only_the_last_picture_is_shown() {
    for last in [false, true] {
        let mut host = Host::new();
        let link = host.link.clone();
        let (sink, shown) = Sink::new();
        decodes(&link, sink);
        let mut key = started(&host.sent.messages());
        let mut keys = vec![key];
        for _ in 0..10 {
            link.set_desktop(false);
            assert_eq!(host.sent.messages(), [Message::StopView(key)]);
            link.set_desktop(true);
            key = started(&host.sent.messages());
            assert!(key.generation > keys.last().unwrap().generation);
            keys.push(key);
        }
        if !last {
            link.set_desktop(false);
            link.set_desktop(false);
            assert_eq!(host.sent.messages(), [Message::StopView(key)], "once");
        }
        // The host was slow, and answers everything now.
        for key in &keys {
            host.says(Message::ViewStarted { key: *key, pixels: size(2, 2) });
            host.shows(*key, 0);
            if *key != *keys.last().unwrap() || !last {
                host.says(Message::ViewStopped { key: *key, reason: StopReason::Asked });
            }
        }
        host.is_heard();
        assert_eq!(link.desktop(), if last { Desktop::On } else { Desktop::Off });
        assert_eq!(link.desktop_wanted(), last);
        // Cleared once or more, as the decoder found the time.
        let next = || shown.recv_timeout(SOON);
        if last {
            let frame = std::iter::repeat_with(next).find(|shown| *shown != Ok(Shown::Cleared));
            assert_eq!(frame, Some(Ok(Shown::Frame(Some(key), 0))));
        }
        link.desktop.decoding.end();
        while let Ok(rest) = next() {
            assert_eq!(rest, Shown::Cleared);
        }
    }
}

#[test]
fn switching_off_takes_away_also_the_picture_that_is_just_being_decoded() {
    let mut host = Host::new();
    let link = host.link.clone();
    let (sink, shown, go) = Sink::slow();
    decodes(&link, sink);
    let first = started(&host.sent.messages());
    host.shows(first, 0);
    host.shows(first, 1);
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Frame(Some(first), 0)));
    link.set_desktop(false);
    link.set_desktop(true);
    let messages = host.sent.messages();
    let second = started(&messages);
    host.shows(first, 2);
    host.shows(second, 0);
    host.is_heard();
    go.send(()).unwrap();
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Cleared), "after the picture, so that it does not stay");
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Frame(Some(second), 0)));
    go.send(()).unwrap();
    assert_eq!(host.sent.messages(), [], "the old picture is neither confirmed nor asked for again");
}

#[test]
fn switching_off_takes_the_picture_away_also_while_nothing_is_connected() {
    let mut host = Host::new();
    let link = host.link.clone();
    let (sink, shown) = Sink::new();
    decodes(&link, sink);
    let key = started(&host.sent.messages());
    host.shows(key, 0);
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Frame(Some(key), 0)));
    link.hang_up();
    assert!(shown.try_recv().is_err(), "the last picture stays while the connection is made again");
    link.set_desktop(false);
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Cleared));
    // Where there is none, none is taken away.
    link.set_desktop(false);
    link.desktop.decoding.end();
    assert_eq!(shown.recv_timeout(SOON), Ok(Shown::Cleared), "the decoder's end");
    assert!(shown.recv_timeout(SOON).is_err(), "and nothing besides");
}

#[test]
fn what_is_about_desktop_carries_its_key_and_nothing_is_said_while_it_is_off() {
    let host = Host::new();
    let link = host.link.clone();
    let key = started(&host.sent.messages());
    link.set_max_resolution(MaxRes::P1080, 800, 600);
    let ceiling = Message::MaxResolution { cap: MaxRes::P1080, view_width: 800, view_height: 600 };
    assert_eq!(host.sent.messages(), [ceiling.in_view(key)]);
    link.set_desktop(false);
    link.set_max_resolution(MaxRes::P720, 400, 300);
    assert_eq!(host.sent.messages(), [Message::StopView(key)]);
    link.set_desktop(true);
    let messages = host.sent.messages();
    let Message::StartView(StartView { source, cap, view_width, view_height, .. }) = messages[0] else {
        panic!("{messages:?}")
    };
    assert_eq!((source, cap, view_width, view_height), (Source::Desktop, MaxRes::P720, 400, 300));
}

#[test]
fn desktop_gets_input_only_with_the_focus_which_the_host_hears_of_first() {
    let host = Host::new();
    let link = host.link.clone();
    let key = started(&host.sent.messages());
    link.desktop_input(PRESS);
    assert_eq!(host.sent.messages(), []);
    link.set_desktop_focused(true);
    link.desktop_input(MOVE);
    link.set_desktop_focused(false);
    link.desktop_input(PRESS);
    let input = Message::Input(MOVE).in_view(key);
    assert_eq!(host.sent.messages(), [Message::FocusView(Some(key)), input, Message::FocusView(None)]);
    // A new generation gets the focus that its window still has.
    link.set_desktop_focused(true);
    link.set_desktop(false);
    link.desktop_input(PRESS);
    let messages = host.sent.messages();
    assert_eq!(messages, [Message::FocusView(Some(key)), Message::StopView(key), Message::FocusView(None)]);
    link.set_desktop(true);
    let messages = host.sent.messages();
    assert_eq!(messages[1..], [Message::FocusView(Some(started(&messages)))]);
}

#[test]
fn a_host_that_cannot_show_desktop_is_asked_again_later_but_not_at_once() {
    let mut host = Host::new();
    let link = host.link.clone();
    for failures in 1..=3u64 {
        let key = started(&host.sent.messages());
        host.says(Message::ViewStopped { key, reason: StopReason::CaptureFailed });
        host.waits_for(Told::Views);
        let failed = Desktop::Failed { reason: StopReason::CaptureFailed, again: true };
        assert_eq!(link.desktop(), failed);
        let now = Instant::now();
        assert!(!link.views().retry_desktop(&link.desktop, now + Duration::from_secs(failures)));
        assert_eq!(host.sent.messages(), [], "after {failures} failures");
        assert!(link.views().retry_desktop(&link.desktop, now + Duration::from_secs(31)));
        assert_eq!(link.desktop(), Desktop::Starting);
    }
    // Off means off for that as well.
    let key = started(&host.sent.messages());
    host.says(Message::ViewStopped { key, reason: StopReason::CaptureFailed });
    host.waits_for(Told::Views);
    link.set_desktop(false);
    assert!(!link.views().retry_desktop(&link.desktop, Instant::now() + Duration::from_secs(60)));
    assert_eq!((host.sent.messages(), link.desktop()), (vec![], Desktop::Off));
}

#[test]
fn a_missing_permission_waits_for_the_user_who_can_ask_again_at_once() {
    let mut host = Host::new();
    let link = host.link.clone();
    let key = started(&host.sent.messages());
    host.says(Message::ViewStopped { key, reason: StopReason::NoPermission });
    host.waits_for(Told::Views);
    assert_eq!(link.desktop(), Desktop::Failed { reason: StopReason::NoPermission, again: false });
    assert!(!link.views().retry_desktop(&link.desktop, Instant::now() + Duration::from_secs(3600)));
    link.set_desktop(true);
    started(&host.sent.messages());
}

#[test]
fn a_host_without_views_shows_desktop_and_is_told_nothing_it_does_not_know() {
    let link = Link::new();
    assert!(link.accept_desktop_only(|| true));
    let sent = connect(&link, PROTOCOL_VERSION);
    link.set_desktop(false);
    assert!(link.desktop_wanted(), "it cannot be switched off");
    assert_eq!((link.session(), link.desktop()), (Session::DesktopOnly, Desktop::On));
    link.set_desktop_focused(true);
    link.set_desktop_focused(false);
    link.list_windows();
    let (sink, _shown) = Sink::new();
    let window = OpenWindow { handle: macremote_proto::WindowHandle(1), sink, news: Box::new(|_| {}) };
    assert_eq!(link.open_window(window).err(), Some(NotOpened::NotConnected));
    assert_eq!(sent.messages(), []);
    link.desktop_input(PRESS);
    link.set_max_resolution(MaxRes::P720, 4, 3);
    let ceiling = Message::MaxResolution { cap: MaxRes::P720, view_width: 4, view_height: 3 };
    assert_eq!(sent.messages(), [Message::Input(PRESS), ceiling], "as ever, and without an envelope");
}

#[test]
fn without_desktop_a_host_that_knows_nothing_else_is_not_accepted() {
    let link = Link::new();
    link.set_desktop(false);
    assert!(!link.accept_desktop_only(|| true));
    assert_eq!(link.session(), Session::None);
    link.set_desktop(true);
    assert!(!link.accept_desktop_only(|| false), "the user has left");
    assert_eq!(link.session(), Session::None);
    assert!(link.accept_desktop_only(|| true));
}

#[test]
fn a_hello_of_the_wrong_kind_of_session_ends_the_connection() {
    let mut host = Host::new();
    host.says(Message::Hello { version: PROTOCOL_VERSION, width: 1, height: 1, locked: false });
    assert!(host.told.recv_timeout(SOON).is_err(), "nobody reads on");
    let mut host = Host::new();
    host.says(Message::Hello { version: VIEWS_SINCE, width: 1, height: 1, locked: false });
    assert_eq!(host.told.recv_timeout(SOON), Ok(Told::Connected), "the size comes with Desktop");
}

#[test]
fn desktop_takes_the_size_of_another_display_that_the_host_says_hello_with() {
    let mut host = Host::new();
    let key = started(&host.sent.messages());
    host.says(Message::Hello { version: VIEWS_SINCE, width: 9, height: 9, locked: false });
    host.says(Message::ViewStarted { key, pixels: size(1600, 1000) });
    host.waits_for(Told::Size(1600, 1000));
    // The host captures another display in the same generation.
    host.says(Message::Hello { version: VIEWS_SINCE, width: 1440, height: 900, locked: false });
    host.waits_for(Told::Size(1440, 900));
    while host.told.try_recv().is_ok() {}
    host.link.set_desktop(false);
    host.says(Message::ViewStopped { key, reason: StopReason::Asked });
    host.says(Message::Hello { version: VIEWS_SINCE, width: 9, height: 9, locked: false });
    let told: Vec<Told> =
        std::iter::from_fn(|| host.told.recv_timeout(SOON).ok()).take_while(|told| *told != Told::Connected).collect();
    assert!(!told.iter().any(|told| matches!(told, Told::Size(..))), "nor without Desktop: {told:?}");
}
