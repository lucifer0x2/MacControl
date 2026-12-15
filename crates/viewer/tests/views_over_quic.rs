//! The link of the viewer against a host played by the test, over real
//! signalling and QUIC on this machine.

#[path = "views_over_quic/host.rs"]
#[allow(dead_code, reason = "shared with other tests")]
mod host;

use host::{loopback, sink, By, Shown, Told, Viewer, SOON};
use macremote_proto::{Message, StopReason, ViewKey, WindowHandle};
use macremote_transport::Views;
use macremote_viewer::net::{Desktop, OpenWindow, Session, WindowEnd, WindowNews};
use std::sync::mpsc;

const EVERY_WAY: [By; 3] = [By::OrderedStream, By::Datagrams, By::OwnStream];

#[test]
fn late_frames_of_an_old_generation_are_shown_on_no_way_they_can_come() {
    for by in EVERY_WAY {
        let viewer = Viewer::new();
        let (dial, dialled) = loopback(Views::Offered);
        viewer.link.connect(dial, false);
        let host = dialled.host();
        viewer.waits_for(Told::Connected(true));
        let first = host.starts();
        host.shows_at(Some(first), 0, 100, by);
        assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Picture(Some(first), 100)), "{by:?}");

        viewer.link.set_desktop(false);
        assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Cleared));
        assert_eq!(host.hears(), Message::StopView(first));
        host.shows_at(Some(first), 1, 101, by);
        viewer.link.set_desktop(true);
        let second = host.starts();
        assert!(second.generation > first.generation);
        host.shows_at(Some(first), 2, 102, by);
        host.shows_at(Some(second), 0, 200, by);
        host.shows_at(Some(first), 3, 103, by);
        assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Picture(Some(second), 200)), "{by:?}");
        host.shows_at(Some(second), 1, 201, by);
        assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Picture(Some(second), 201)), "{by:?}");
    }
}

#[test]
fn a_window_goes_on_while_desktop_is_switched_ten_times_on_one_connection() {
    let viewer = Viewer::new();
    let (dial, dialled) = loopback(Views::Offered);
    viewer.link.connect(dial, false);
    let host = dialled.host();
    viewer.waits_for(Told::Connected(true));
    let mut desktop = host.starts();
    let ((window_sink, window_shown), (tell, news)) = (sink(), mpsc::channel());
    let news_of_window = Box::new(move |told| tell.send(told).unwrap());
    let open = OpenWindow { handle: WindowHandle(5), sink: window_sink, news: news_of_window };
    let remote = viewer.link.open_window(open).unwrap();
    let window = host.starts();
    let mut number = 0;
    let mut window_advances = || {
        host.shows(Some(window), number, By::OwnStream);
        assert_eq!(window_shown.recv_timeout(SOON), Ok(Shown::Picture(Some(window), number.into())));
        number += 1;
    };
    window_advances();
    for _ in 0..10 {
        viewer.link.set_desktop(false);
        assert_eq!(host.hears(), Message::StopView(desktop));
        window_advances();
        viewer.link.set_desktop(true);
        desktop = host.starts();
        host.shows(Some(desktop), 0, By::OwnStream);
        window_advances();
    }
    let last = std::iter::repeat_with(|| viewer.desktop.recv_timeout(SOON).unwrap());
    last.take_while(|shown| *shown != Shown::Picture(Some(desktop), 0)).for_each(drop);
    remote.close();
    assert_eq!(host.hears(), Message::StopView(window));
    let heard: Vec<_> = news.iter().collect();
    assert_eq!(heard.first(), Some(&WindowNews::Starting(window)));
    assert_eq!(heard.last(), Some(&WindowNews::Ended(WindowEnd::Closed)));
    assert_eq!(heard.len(), 3, "it was started once: {heard:?}");
    assert_eq!(dialled.asked_for.try_iter().count(), 1, "one connection throughout");
    assert_eq!(viewer.link.desktop(), Desktop::On);
}

#[test]
fn desktop_stays_off_when_the_connection_is_lost_and_made_again() {
    let viewer = Viewer::new();
    let (dial, dialled) = loopback(Views::Offered);
    viewer.link.connect(dial, false);
    let host = dialled.host();
    let desktop = host.starts();
    viewer.waits_for(Told::Connected(true));
    viewer.link.set_desktop(false);
    assert_eq!(host.hears(), Message::StopView(desktop));
    let ((window_sink, _shown), (tell, news)) = (sink(), mpsc::channel());
    let news_of_window = Box::new(move |told| tell.send(told).unwrap());
    let open = OpenWindow { handle: WindowHandle(5), sink: window_sink, news: news_of_window };
    viewer.link.open_window(open).unwrap();
    host.starts();

    host.handle.close();
    viewer.waits_for(Told::Connected(false));
    let next = dialled.host();
    viewer.waits_for(Told::Connected(true));
    assert_eq!(dialled.asked_for.try_iter().collect::<Vec<_>>(), [Views::Offered, Views::Required]);
    assert_eq!(news.iter().last(), Some(WindowNews::Ended(WindowEnd::Disconnected)));
    assert_eq!(viewer.link.open_windows(), 0);
    viewer.link.list_windows();
    assert!(matches!(next.hears(), Message::ListWindows { .. }), "nothing was started before");
}

#[test]
fn a_host_without_views_is_not_connected_to_while_desktop_is_off() {
    let viewer = Viewer::new();
    viewer.link.set_desktop(false);
    let (dial, dialled) = loopback(Views::Off);
    viewer.link.connect(dial, true);
    viewer.waits_for(Told::ViewsMissing);
    assert_eq!(dialled.asked_for.try_iter().collect::<Vec<_>>(), [Views::Required]);
    assert!(dialled.no_host() && !viewer.link.connected());
    assert_eq!(viewer.link.session(), Session::None);

    // Desktop is the user's explicit choice, and then it works as ever.
    viewer.link.set_desktop(true);
    let (dial, dialled) = loopback(Views::Off);
    viewer.link.connect(dial, false);
    let host = dialled.host();
    viewer.waits_for(Told::Connected(true));
    assert_eq!(viewer.link.session(), Session::DesktopOnly);
    assert!(matches!(host.hears(), Message::MaxResolution { .. }), "and no view is asked for");
    host.shows_at(None, 0, 300, By::Datagrams);
    assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Picture(None, 300)));
    viewer.link.set_desktop(false);
    host.shows_at(None, 1, 301, By::Datagrams);
    assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Picture(None, 301)), "it cannot be switched off");
}

#[test]
fn an_old_host_that_is_reached_after_the_user_left_decides_nothing() {
    let viewer = Viewer::new();
    let (dial, dialled) = loopback(Views::Off);
    let (dial, go) = dial.held_up();
    viewer.link.connect(dial, false);
    assert_eq!(dialled.asked_for.recv_timeout(SOON), Ok(Views::Offered));
    viewer.link.disconnect();
    go.send(()).unwrap();
    let late = dialled.host();
    assert!(late.is_left(), "it is let go at once");
    assert_eq!(viewer.link.session(), Session::None);
    viewer.link.set_desktop(false);
    assert!(!viewer.link.desktop_wanted(), "the switch is the user's");

    let (dial, dialled) = loopback(Views::Offered);
    viewer.link.connect(dial, false);
    let host = dialled.host();
    viewer.waits_for(Told::Connected(true));
    viewer.link.list_windows();
    assert!(matches!(host.hears(), Message::ListWindows { .. }), "no Desktop before");
}

#[test]
fn a_lost_window_is_told_but_not_to_a_user_who_left() {
    for lost in [true, false] {
        let viewer = Viewer::new();
        viewer.link.set_desktop(false);
        let (dial, dialled) = loopback(Views::Offered);
        viewer.link.connect(dial, false);
        let host = dialled.host();
        viewer.waits_for(Told::Connected(true));
        let open = OpenWindow { handle: WindowHandle(5), sink: sink().0, news: Box::new(|_| {}) };
        viewer.link.open_window(open).unwrap();
        if lost {
            host.handle.close();
            viewer.waits_for(Told::Ended(WindowEnd::Disconnected));
        } else {
            viewer.link.disconnect();
            let told = || viewer.told.recv_timeout(SOON).expect("it is told in time");
            let before = std::iter::repeat_with(told).take_while(|told| *told != Told::Connected(false));
            assert!(before.into_iter().all(|told| !matches!(told, Told::Ended(_))));
            assert!(viewer.told.try_iter().all(|told| !matches!(told, Told::Ended(_))));
        }
    }
}

#[test]
fn views_may_come_on_different_ways_and_the_end_of_one_is_not_that_of_the_other() {
    let viewer = Viewer::new();
    let (dial, dialled) = loopback(Views::Offered);
    viewer.link.connect(dial, false);
    let host = dialled.host();
    viewer.waits_for(Told::Connected(true));
    let desktop = host.starts();
    let (window_sink, window_shown) = sink();
    let open = OpenWindow { handle: WindowHandle(5), sink: window_sink, news: Box::new(|_| {}) };
    viewer.link.open_window(open).unwrap();
    let window = host.starts();
    let shown = |key: ViewKey, number: u64| Ok(Shown::Picture(Some(key), number));
    for number in 0..5 {
        host.shows(Some(desktop), number, By::Datagrams);
        host.shows(Some(window), number, By::OwnStream);
        assert_eq!(viewer.desktop.recv_timeout(SOON), shown(desktop, number.into()));
        assert_eq!(window_shown.recv_timeout(SOON), shown(window, number.into()));
    }
    host.says(Message::ViewStopped { key: desktop, reason: StopReason::EncoderFailed });
    assert_eq!(viewer.desktop.recv_timeout(SOON), Ok(Shown::Cleared));
    assert_eq!(viewer.link.desktop(), Desktop::Failed { reason: StopReason::EncoderFailed, again: true });
    host.shows(Some(window), 5, By::OwnStream);
    assert_eq!(window_shown.recv_timeout(SOON), shown(window, 5));
}
