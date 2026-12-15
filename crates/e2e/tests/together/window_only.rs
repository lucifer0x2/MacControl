//! A session that is only about a window: from the first moment to the last
//! nothing of the display is captured, encoded, sent or shown, whatever happens
//! to the window, the host's screen or the connection.

use crate::in_every_mode;
use crate::support::screen::Seen;
use crate::support::{Rig, Setup, Told, Window, A_WHILE, LETTER, PAGE};
use macremote_host::stage::Problem;
use macremote_proto::{StopReason, ViewKey};
use macremote_transport::Views;
use macremote_viewer::net::{Desktop, Suspension, WindowEnd};

/// Waits until the window goes on in a later generation than `before`.
fn comes_back(rig: &Rig, window: &Window, before: ViewKey) {
    let picture = window.screen.first_after(Some(before));
    assert!(rig.is_fresh(&picture), "a fresh start: {picture:?}");
    window.ready();
}

fn nothing_of_the_desktop(setup: Setup) {
    let rig = Rig::connected(setup, false);
    assert!(rig.views() && rig.link.desktop() == Desktop::Off);
    assert_eq!(rig.route.dialled.all(), [Views::Required], "a host without views would show its desktop");
    std::thread::sleep(A_WHILE);
    rig.no_desktop_ever("before a window is picked");
    let titles = |rig: &Rig| rig.list().iter().map(|info| info.title.as_str().to_string()).collect::<Vec<_>>();
    assert_eq!(titles(&rig), ["Window 11", "Window 12"]);
    assert!(rig.host().monitor.views().is_empty(), "a list starts nothing");

    let window = rig.open(LETTER);
    let first = window.ready();
    window.screen.more(10);
    assert_eq!(rig.host().monitor.views().iter().map(|view| view.view).collect::<Vec<_>>(), [1]);
    assert_eq!(rig.machine.mac.with(|world| world.source(PAGE).begun), 0, "only its own stream");
    rig.no_desktop_ever("while a window is open");

    // The system ends the capture, and another one follows.
    rig.machine.mac.with(|world| world.end_captures(LETTER));
    window.screen.seen.wait("a picture of the next capture", |seen| {
        let of_it = |seen: &Seen| matches!(seen, Seen::Picture(picture) if picture.mark.run == 2);
        seen.iter().any(of_it).then_some(())
    });
    assert_eq!(window.key(), first, "that is the host's own business");
    rig.no_desktop_ever("after a capture has broken");

    rig.pause();
    rig.no_desktop_ever("during a pause");
    assert!(window.screen.is_clear());
    rig.resume();
    comes_back(&rig, &window, first);
    rig.no_desktop_ever("after a pause");

    let (before, news) = (window.key(), window.news.len());
    rig.lock(true);
    assert_eq!(window.suspended(news), Suspension::Locked);
    rig.no_desktop_ever("behind a lock");
    rig.lock(false);
    comes_back(&rig, &window, before);
    rig.no_desktop_ever("after the unlock");

    let before = window.key();
    rig.pause_until_the_display_sleeps();
    rig.resume_and_wake_the_display();
    comes_back(&rig, &window, before);
    rig.no_desktop_ever("after the display has woken");

    let told = rig.told.len();
    rig.host().handle.close();
    assert_eq!(window.ended(), WindowEnd::Disconnected, "its handle meant that connection");
    rig.told
        .wait("the next connection", |told_so_far| told_so_far[told..].contains(&Told::Connected(true)).then_some(()));
    assert_eq!(rig.route.dialled.all(), [Views::Required; 2]);
    std::thread::sleep(A_WHILE);
    rig.no_desktop_ever("after the connection was opened again");

    // Without the permission the window ends, with the reason.
    let window = rig.open(PAGE);
    window.ready();
    rig.machine.mac.with(|world| {
        world.source(PAGE).problem = Some(Problem::NoPermission);
        world.end_captures(PAGE);
    });
    assert_eq!(window.ended(), WindowEnd::Stopped(StopReason::NoPermission));
    rig.no_desktop_ever("after the capture has failed");

    let window = rig.open(LETTER);
    window.ready();
    window.remote.close();
    assert_eq!((window.ended(), rig.link.open_windows()), (WindowEnd::Closed, 0));
    std::thread::sleep(A_WHILE);
    rig.no_desktop_ever("after the last window has closed");
    assert!(rig.link.connected() && rig.list().len() == 2, "the picker goes on");
    assert_eq!(rig.route.hosts.len(), 2);
    rig.end();
}

in_every_mode!(
    nothing_of_the_desktop,
    with_desktop_off_nothing_of_it_is_captured_sent_or_shown,
    hw_with_desktop_off_nothing_of_it_is_captured_sent_or_shown
);
