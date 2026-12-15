//! Closing, taking a break and leaving, with any of the views there are.

use crate::in_every_mode;
use crate::support::typist::{arrived, held, Held};
use crate::support::window::{key, pointer};
use crate::support::{until, Rig, Setup, Told, Window, A_WHILE, LETTER};
use macremote_host::session::ViewState;
use macremote_host::synthetic::DISPLAY;
use macremote_proto::buttons::LEFT;
use macremote_proto::{StopReason, ViewKey};
use macremote_viewer::net::{Desktop, Suspension, WindowEnd};
use std::time::{Duration, Instant};

const ASKED: ViewState = ViewState::Stopped(StopReason::Asked);

/// The window of the host is as it was, and nobody has told it to close.
fn source_is_untouched(rig: &Rig, input: usize) {
    assert!(rig.machine.mac.with(|world| world.windows[&LETTER].on_screen));
    let did = rig.machine.mac.did();
    assert_eq!(arrived(&did, LETTER).len(), input, "nothing was typed into it to close it");
    assert_eq!(held(&did), Held::default());
}

fn the_last_window_closes(setup: Setup) {
    for desktop in [true, false] {
        let rig = Rig::connected(setup, desktop);
        let window = rig.open(LETTER);
        window.remote.set_focused(true);
        window.ready();
        // Closed with a key and a button down.
        window.send(key(1, true)).unwrap();
        until("a click goes", || window.send(pointer(0.5, 0.5, LEFT)).is_some());
        until("both are down", || held(&rig.machine.mac.did()).window.1 == LEFT);
        let input = arrived(&rig.machine.mac.did(), LETTER).len();

        window.remote.close();
        assert_eq!((window.ended(), rig.link.open_windows()), (WindowEnd::Closed, 0));
        assert!(rig.told.with(|told| told.contains(&Told::WindowEnded(WindowEnd::Closed))));
        let host = rig.host();
        until("the host stops it", || host.view(1).state == ASKED);
        until("its picture is gone", || window.screen.is_clear());
        source_is_untouched(&rig, input);
        let stopped = host.view(1);
        if desktop {
            rig.desktop.more(10);
            assert_eq!(rig.link.desktop(), Desktop::On);
        } else {
            std::thread::sleep(A_WHILE);
            rig.no_desktop_ever("after the window has closed");
        }
        assert_eq!(host.view(1), stopped, "nothing of it goes on");
        assert!(rig.link.connected() && rig.route.hosts.len() == 1);
        // Back in the picker, the same window can be opened again.
        rig.open(LETTER).ready();
        rig.end();
    }
}

in_every_mode!(
    the_last_window_closes,
    closing_the_last_window_leaves_the_session_and_its_source_alone,
    hw_closing_the_last_window_leaves_the_session_and_its_source_alone
);

/// What a break begins with: some views, or none.
fn with_views(setup: Setup, desktop: bool, window: bool) -> (Rig, Option<Window>) {
    let rig = Rig::connected(setup, desktop);
    let window = window.then(|| rig.open(LETTER));
    if let Some(window) = &window {
        window.remote.set_focused(true);
        window.ready();
    }
    if desktop {
        rig.desktop.more(3);
    }
    (rig, window)
}

fn a_break(setup: Setup) {
    std::thread::scope(|scope| {
        for (desktop, with_window) in [(false, false), (true, false), (false, true), (true, true)] {
            scope.spawn(move || a_break_from(setup, desktop, with_window));
        }
    });
}

fn a_break_from(setup: Setup, desktop: bool, with_window: bool) {
    let (rig, window) = with_views(setup, desktop, with_window);
    for _ in 0..2 {
        let before: Option<ViewKey> = rig.desktop.latest().and_then(|picture| picture.key);
        let window_before = window.as_ref().map(|window| (window.key(), window.news.len()));
        rig.pause();
        until("no picture stays", || {
            rig.desktop.is_clear() && window.as_ref().is_none_or(|window| window.screen.is_clear())
        });
        let host = rig.host();
        let paused = host.monitor.views();
        assert_eq!(paused.len(), usize::from(desktop) + usize::from(with_window));
        assert!(paused.iter().all(|view| view.state == ASKED), "{paused:?}");
        if let (Some(window), Some((_, news))) = (&window, window_before) {
            assert_eq!(window.suspended(news), Suspension::Paused);
            let input = rig.machine.mac.did();
            window.send(key(2, true));
            window.remote.resize(window.key(), 1, macremote_proto::Size::new(90, 90).unwrap());
            std::thread::sleep(A_WHILE);
            assert_eq!(rig.machine.mac.did(), input, "a window takes nothing during a break");
        } else {
            std::thread::sleep(A_WHILE);
        }
        assert_eq!(host.monitor.views(), paused, "nothing moves during a break");
        let running = rig.machine.mac.with(|world| world.source(DISPLAY).running + world.source(LETTER).running);
        assert_eq!(running, 0);

        rig.resume();
        if desktop {
            let picture = rig.desktop.first_after(before);
            assert!(rig.is_fresh(&picture), "{picture:?}");
            rig.desktop.more(3);
        }
        if let (Some(window), Some((key_before, _))) = (&window, window_before) {
            let picture = window.screen.first_after(Some(key_before));
            assert!(rig.is_fresh(&picture), "{picture:?}");
            window.ready();
            let input = arrived(&rig.machine.mac.did(), LETTER).len();
            until("it takes input again", || {
                window.send(key(3, true));
                window.send(key(3, false));
                arrived(&rig.machine.mac.did(), LETTER).len() >= input + 2
            });
        }
    }
    if !desktop {
        rig.no_desktop_ever("with breaks");
    }
    assert_eq!(rig.route.hosts.len(), 1, "one connection");
    rig.end();
}

in_every_mode!(
    a_break,
    a_break_suspends_all_views_and_brings_back_those_that_were_there,
    hw_a_break_suspends_all_views_and_brings_back_those_that_were_there
);

/// The display is awake, so nothing has to be waited for.
fn soon_back(setup: Setup) {
    let (rig, window) = with_views(setup, true, true);
    let window = window.unwrap();
    let (mut desktop_took, mut window_took) = (Vec::new(), Vec::new());
    for round in 1..=5 {
        let (before, window_before) = (rig.desktop.latest().unwrap().key, window.key());
        rig.pause();
        std::thread::sleep(round * Duration::from_millis(130));
        let resumed = Instant::now();
        rig.link.resume();
        desktop_took.push(rig.desktop.first_after(before).at - resumed);
        window_took.push(window.screen.first_after(Some(window_before)).at - resumed);
    }
    println!("{:?}: after a break Desktop was back in {desktop_took:?}, the window in {window_took:?}", setup.mode);
    let longest = desktop_took.iter().chain(&window_took).max().unwrap();
    assert!(longest.as_millis() < 500, "Desktop took {desktop_took:?}, the window {window_took:?}");
    rig.end();
}

in_every_mode!(soon_back, after_a_break_both_views_are_back_at_once, hw_after_a_break_both_views_are_back_at_once);

fn changes_during_a_break(setup: Setup) {
    let (rig, window) = with_views(setup, true, true);
    let window = window.unwrap();
    rig.pause();
    rig.link.set_desktop(false);
    window.remote.close();
    let pictures = rig.machine.mac.with(|world| world.source(DISPLAY).pictures);
    rig.resume();
    std::thread::sleep(A_WHILE);
    assert!(rig.host().monitor.views().iter().all(|view| view.state == ASKED));
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).pictures), pictures, "not for a moment");
    assert_eq!((rig.link.desktop(), window.ended()), (Desktop::Off, WindowEnd::Closed));

    rig.pause();
    rig.link.set_desktop(true);
    let before = rig.desktop.pictures().last().unwrap().key;
    std::thread::sleep(A_WHILE);
    assert!(rig.desktop.is_clear());
    rig.resume();
    rig.desktop.first_after(before);
    rig.end();
}

in_every_mode!(
    changes_during_a_break,
    what_is_switched_or_closed_during_a_break_is_so_after_it,
    hw_what_is_switched_or_closed_during_a_break_is_so_after_it
);

/// Both views are up when the display has to wake first.
fn the_display_wakes(setup: Setup) {
    let (rig, window) = with_views(setup, true, true);
    let window = window.unwrap();
    let (before, window_before) = (rig.desktop.latest().unwrap().key, window.key());
    rig.pause_until_the_display_sleeps();
    let told = rig.told.len();
    rig.resume_and_wake_the_display();
    let awake = Instant::now();
    let picture = rig.desktop.first_after(before);
    window.screen.first_after(Some(window_before));
    let failures: Vec<Told> = rig.told.with(|all| {
        let failed = |told: &&Told| matches!(told, Told::Desktop(Desktop::Failed { .. }));
        all[told..].iter().filter(failed).cloned().collect()
    });
    let took = picture.at.saturating_duration_since(awake);
    assert!(failures.is_empty(), "the user is told of a failure where there is none: {failures:?}, after {took:?}");
    assert!(took.as_millis() < 1000, "Desktop is there {took:?} after the display");
    rig.end();
}

in_every_mode!(
    the_display_wakes,
    after_a_break_the_desktop_is_there_as_soon_as_the_display_is_awake,
    hw_after_a_break_the_desktop_is_there_as_soon_as_the_display_is_awake
);

fn the_user_leaves(setup: Setup) {
    let (rig, window) = with_views(setup, true, true);
    let window = window.unwrap();
    window.send(key(1, true)).unwrap();
    until("it is down", || held(&rig.machine.mac.did()) != Held::default());
    rig.link.disconnect();
    assert_eq!(window.ended(), WindowEnd::Disconnected);
    rig.told.wait("it is over", |told| (told.last() == Some(&Told::Connected(false))).then_some(()));
    assert_eq!(rig.host().ended(), Ok(()));
    until("its picture is gone", || window.screen.is_clear());
    assert_eq!((rig.link.open_windows(), rig.link.desktop()), (0, Desktop::Off));
    source_is_untouched(&rig, 1);
    let shown = rig.desktop.seen.len();
    std::thread::sleep(A_WHILE);
    assert_eq!((rig.route.dialled.len(), rig.desktop.seen.len()), (1, shown), "and stays over");
    rig.end();
}

in_every_mode!(
    the_user_leaves,
    disconnecting_ends_every_view_and_leaves_the_source_alone,
    hw_disconnecting_ends_every_view_and_leaves_the_source_alone
);
