//! The host's screen is locked while a window is open.

use crate::in_every_mode;
use crate::support::typist::{arrived, held, Held};
use crate::support::window::key;
use crate::support::{until, Rig, Setup, Window, A_WHILE, LETTER};
use macremote_host::session::ViewState;
use macremote_host::synthetic::{self, Did, DISPLAY};
use macremote_proto::{InputEvent, StopReason, ViewKey};
use macremote_viewer::net::{Desktop, Listing, NotOpened, Suspension, WindowEnd};

/// A window that is used, with a key down, and then the lock.
fn locked(setup: Setup, desktop: bool) -> (Rig, Window, ViewKey) {
    let rig = Rig::connected(setup, desktop);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    let key_before = window.ready();
    window.send(key(1, true)).unwrap();
    until("a key is down", || !held(&rig.machine.mac.did()).window.0.is_empty());
    let news = window.news.len();
    rig.lock(true);
    assert_eq!(window.suspended(news), Suspension::Locked);
    (rig, window, key_before)
}

fn window_behind_a_lock(setup: Setup) {
    let (rig, window, before) = locked(setup, false);
    until("its picture is gone", || window.screen.is_clear());
    assert_eq!(rig.link.window_list().listing, Listing::Locked, "no names either");
    until("the key is let go", || held(&rig.machine.mac.did()) == Held::default());
    let host = rig.host();
    until("the host stops it", || host.view(1).state == ViewState::Stopped(StopReason::Locked));
    let stopped = host.view(1);
    let did = rig.machine.mac.did();
    window.send(key(2, true));
    window.remote.set_focused(false);
    window.remote.set_focused(true);
    window.send(key(3, true));
    let handle = macremote_proto::WindowHandle(1);
    assert_eq!(rig.try_open(LETTER, handle).err(), Some(NotOpened::Locked));
    let lists = rig.machine.mac.with(|world| world.lists);
    rig.link.list_windows();
    until("the answer", || !rig.link.window_list().loading);
    assert_eq!(rig.link.window_list().listing, Listing::Locked);
    std::thread::sleep(A_WHILE);
    assert_eq!(rig.machine.mac.did(), did, "nothing is done behind the lock screen");
    assert_eq!(host.view(1), stopped, "nothing of the window leaves the host");
    assert_eq!(rig.machine.mac.with(|world| world.source(LETTER).running), 0, "or is captured");
    assert_eq!(rig.machine.mac.with(|world| world.lists), lists, "and nothing looked at");
    rig.no_desktop_ever("behind the lock");

    // The user asks for Desktop and unlocks the Mac there.
    window.remote.set_focused(false);
    rig.desktop_on();
    rig.desktop.more(3);
    rig.link.set_desktop_focused(true);
    let password = InputEvent::Key { code: 9, down: true, flags: 0 };
    rig.link.desktop_input(password);
    until("it can be typed", || rig.machine.mac.did().last() == Some(&Did::Desktop(password)));
    assert!(window.screen.is_clear() && window.key() == before);

    rig.lock(false);
    let picture = window.screen.first_after(Some(before));
    assert!(rig.is_fresh(&picture) && picture.key > Some(before), "{picture:?}");
    window.ready();
    rig.desktop.more(3);
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).begun), 1, "Desktop went on throughout");
    assert!(arrived(&rig.machine.mac.did(), LETTER).len() == 1, "it has not the focus yet");
    rig.link.set_desktop_focused(false);
    window.remote.set_focused(true);
    until("it takes input", || {
        window.send(key(4, true));
        window.send(key(4, false));
        arrived(&rig.machine.mac.did(), LETTER).len() > 2
    });
    rig.end();
}

in_every_mode!(
    window_behind_a_lock,
    a_window_is_gone_behind_a_lock_and_back_after_it,
    hw_a_window_is_gone_behind_a_lock_and_back_after_it
);

/// What became of the window while nobody could see it.
fn not_the_same_after_the_lock(setup: Setup) {
    let closed: fn(&mut synthetic::World) = |world| _ = world.windows.remove(&LETTER);
    let replaced: fn(&mut synthetic::World) = |world| {
        let window = world.windows.remove(&LETTER).unwrap();
        world.windows.insert(LETTER + 100, window);
    };
    let hidden: fn(&mut synthetic::World) = |world| world.windows.get_mut(&LETTER).unwrap().on_screen = false;
    let cases = [
        (closed, StopReason::SourceClosed, 1),
        (replaced, StopReason::SourceClosed, 2),
        (hidden, StopReason::NotAvailable, 1),
    ];
    for (change, reason, left) in cases {
        let (rig, window, _) = locked(setup, false);
        until("its picture is gone", || window.screen.is_clear());
        let shown = window.screen.seen.len();
        rig.machine.mac.with(change);
        rig.lock(false);
        assert_eq!(window.ended(), WindowEnd::Stopped(reason));
        assert_eq!(rig.link.open_windows(), 0);
        assert!(window.screen.is_clear() && window.screen.pictures().len() < shown, "not a single picture");
        assert_eq!(rig.machine.mac.with(|world| world.source(LETTER + 100).begun), 0, "nor one of the other");
        assert_eq!((rig.list().len(), rig.link.desktop()), (left, Desktop::Off));
        rig.no_desktop_ever("after the unlock");
        rig.end();
    }
}

in_every_mode!(
    not_the_same_after_the_lock,
    a_window_that_is_not_the_same_after_a_lock_ends_with_a_reason,
    hw_a_window_that_is_not_the_same_after_a_lock_ends_with_a_reason
);

/// The app is asked for no size meanwhile, but may take another one by itself.
fn another_size_after_the_lock(setup: Setup) {
    let (rig, window, before) = locked(setup, true);
    let size = if setup.hardware { (700.0, 900.0) } else { (130.0, 170.0) };
    rig.machine.mac.with(|world| {
        world.windows.get_mut(&LETTER).unwrap().points =
            macremote_host::stage::Points { width: size.0, height: size.1 };
    });
    rig.lock(false);
    window.screen.first_after(Some(before));
    window.ready();
    let state = window.state().unwrap();
    assert_eq!((state.points.width(), state.points.height()), (size.0 as u32, size.1 as u32));
    window.screen.more(5);
    // `end` compares every picture with what was said about its size.
    rig.end();
}

in_every_mode!(
    another_size_after_the_lock,
    a_window_that_has_another_size_after_a_lock_is_shown_in_that,
    hw_a_window_that_has_another_size_after_a_lock_is_shown_in_that
);

/// The lock comes and goes faster than the host looks.
fn locked_for_a_moment(setup: Setup) {
    let rig = Rig::connected(setup, true);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    for round in 0..20 {
        rig.machine.mac.with(|world| world.locked = true);
        std::thread::sleep(std::time::Duration::from_millis(round * 7));
        rig.machine.mac.with(|world| world.locked = false);
        std::thread::sleep(std::time::Duration::from_millis((20 - round) * 3));
    }
    until("it takes input in the end", || {
        window.send(key(4, true));
        window.send(key(4, false));
        arrived(&rig.machine.mac.did(), LETTER).len() >= 2
    });
    window.screen.more(3);
    rig.desktop.more(3);
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).begun), 1);
    rig.end();
}

in_every_mode!(
    locked_for_a_moment,
    a_window_survives_locks_that_come_and_go,
    hw_a_window_survives_locks_that_come_and_go
);
