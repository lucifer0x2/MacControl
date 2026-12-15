//! A viewer or a host from before there were views, at the other end of a new
//! one. Both are the present code with the capability left out, which is what
//! an old one's signalling looks like.

use crate::in_every_mode;
use crate::support::{until, Rig, Setup, Told, A_WHILE, LETTER};
use macremote_host::synthetic::{Did, DISPLAY};
use macremote_proto::{InputEvent, WindowHandle};
use macremote_transport::Views;
use macremote_viewer::net::{Desktop, Listing, NotOpened, Session};

const KEY: InputEvent = InputEvent::Key { code: 7, down: true, flags: 0 };

/// What anybody had before there were views still works, and no more.
fn desktop_as_it_always_was(rig: &Rig) {
    rig.desktop.more(10);
    assert_eq!((rig.link.session(), rig.link.desktop()), (Session::DesktopOnly, Desktop::On));
    assert!(rig.desktop.pictures().iter().all(|picture| picture.key.is_none()), "nothing is said about views");

    let typed = || rig.machine.mac.did().iter().filter(|did| **did == Did::Desktop(KEY)).count();
    rig.link.desktop_input(KEY);
    until("a key arrives, whatever has the focus", || typed() == 1);

    // What an old host does not know is not asked of it.
    rig.link.set_desktop(false);
    rig.link.list_windows();
    assert_eq!(rig.try_open(LETTER, WindowHandle(1)).err(), Some(NotOpened::NotConnected));
    rig.desktop.more(10);
    assert_eq!((rig.link.desktop(), rig.link.window_list().listing), (Desktop::On, Listing::Unknown));
    assert_eq!(rig.machine.mac.with(|world| (world.lists, world.source(LETTER).begun)), (0, 0));

    rig.lock(true);
    rig.desktop.more(5);
    rig.pause();
    until("the picture is gone", || rig.desktop.is_clear());
    let pictures = rig.machine.mac.with(|world| world.source(DISPLAY).pictures);
    std::thread::sleep(A_WHILE);
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).pictures), pictures);
    rig.resume();
    rig.lock(false);
    rig.desktop.more(5);
    rig.link.desktop_input(KEY);
    until("another key arrives", || typed() == 2);
    assert!(rig.told.with(|told| !told.contains(&Told::ViewsMissing)));
}

fn old_host_with_desktop_on(setup: Setup) {
    let rig = Rig::connected(Setup { host: Views::Off, ..setup }, true);
    assert_eq!(rig.route.dialled.all(), [Views::Offered]);
    desktop_as_it_always_was(&rig);
    rig.end();
}

in_every_mode!(
    old_host_with_desktop_on,
    a_host_without_views_shows_its_desktop_as_before,
    hw_a_host_without_views_shows_its_desktop_as_before
);

fn old_viewer(setup: Setup) {
    let rig = Rig::connected(Setup { old_viewer: true, ..setup }, true);
    desktop_as_it_always_was(&rig);
    rig.end();
}

in_every_mode!(
    old_viewer,
    a_viewer_without_views_gets_the_desktop_as_before,
    hw_a_viewer_without_views_gets_the_desktop_as_before
);

fn old_host_with_desktop_off(setup: Setup) {
    let rig = Rig::new(Setup { host: Views::Off, ..setup });
    rig.link.set_desktop(false);
    rig.link.connect(rig.route.clone(), true);
    rig.told.wait("the host is too old", |told| told.contains(&Told::ViewsMissing).then_some(()));
    std::thread::sleep(A_WHILE);
    assert_eq!(rig.route.dialled.all(), [Views::Required], "and not again by itself");
    assert_eq!((rig.route.hosts.len(), rig.link.connected()), (0, false));
    rig.no_desktop_ever("with a host that could only show that");

    // The user takes Desktop instead.
    rig.link.set_desktop(true);
    rig.connect();
    rig.desktop.more(3);
    assert_eq!(rig.link.session(), Session::DesktopOnly);
    rig.end();
}

in_every_mode!(
    old_host_with_desktop_off,
    a_host_without_views_is_never_asked_for_less_than_its_desktop,
    hw_a_host_without_views_is_never_asked_for_less_than_its_desktop
);

/// The host is another version when the connection is opened again.
fn versions_change_in_between(setup: Setup) {
    let rig = Rig::connected(setup, false);
    let window = rig.open(LETTER);
    window.ready();
    *rig.route.host_views.lock().unwrap() = Views::Off;
    rig.host().handle.close();
    rig.told.wait("the host is too old now", |told| told.contains(&Told::ViewsMissing).then_some(()));
    rig.no_desktop_ever("after the host has gone back to an older version");

    rig.link.set_desktop(true);
    rig.connect();
    rig.desktop.more(3);
    assert_eq!(rig.link.session(), Session::DesktopOnly);
    *rig.route.host_views.lock().unwrap() = Views::Offered;
    rig.host().handle.close();
    until("a session with views", || rig.views());
    rig.desktop.first_after(None);
    rig.open(LETTER).ready();
    rig.end();
}

in_every_mode!(
    versions_change_in_between,
    a_host_may_be_another_version_after_a_lost_connection,
    hw_a_host_may_be_another_version_after_a_lost_connection
);
