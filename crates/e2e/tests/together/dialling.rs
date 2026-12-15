//! The user changes their mind while there is no connection, or not yet.

use crate::in_every_mode;
use crate::support::dial::Route;
use crate::support::machine::Machine;
use crate::support::{until, Rig, Setup, Told, A_WHILE, LETTER};
use macremote_host::session::ViewState;
use macremote_host::synthetic::DISPLAY;
use macremote_viewer::net::{Desktop, Link};

/// Nobody has asked the Mac at the end of this route for its desktop.
fn never_asked(route: &Route, machine: &Machine) {
    for host in route.hosts.all() {
        assert_eq!(host.monitor.view(0), None, "the host was asked for its desktop");
    }
    assert_eq!(machine.mac.with(|world| world.source(DISPLAY).begun), 0);
}

fn another_host_without_desktop(setup: Setup) {
    for before_the_host_has_it in [true, false] {
        let rig = Rig::new(setup);
        let machine = Machine::new(setup.mac(), false);
        let next = Route::new(machine.clone(), &setup);

        // The first host is wanted with its desktop, and is being dialled.
        let held = rig.route.held.lock().unwrap();
        rig.link.connect(rig.route.clone(), true);
        if before_the_host_has_it {
            until("it is dialled", || rig.route.dialled.len() == 1);
        } else {
            rig.host();
        }
        rig.link.disconnect();
        rig.link.set_desktop(false);
        rig.link.connect(next.clone(), true);
        drop(held);

        rig.told.wait("the other host", |told| told.contains(&Told::Connected(true)).then_some(()));
        until("its windows", || {
            rig.link.list_windows();
            std::thread::sleep(std::time::Duration::from_millis(20));
            machine.mac.with(|world| world.lists) > 0
        });
        std::thread::sleep(A_WHILE);
        never_asked(&rig.route, &rig.machine);
        never_asked(&next, &machine);
        assert_eq!((rig.desktop.seen.len(), rig.link.desktop()), (0, Desktop::Off));
        assert_eq!((rig.route.dialled.len(), next.dialled.len()), (1, 1));
        rig.link.disconnect();
        assert!(next.host().ended().is_ok());
        rig.end();
    }
}

in_every_mode!(
    another_host_without_desktop,
    a_desktop_that_was_wanted_of_one_host_is_not_asked_of_the_next,
    hw_a_desktop_that_was_wanted_of_one_host_is_not_asked_of_the_next
);

/// The same host all the time, and the switch moves while it is dialled.
fn switched_while_dialling(setup: Setup) {
    for last in [false, true] {
        let rig = Rig::new(setup);
        let held = rig.route.held.lock().unwrap();
        rig.link.set_desktop(!last);
        rig.link.connect(rig.route.clone(), false);
        rig.host();
        rig.link.set_desktop(last);
        drop(held);
        rig.told.wait("the host", |told| told.contains(&Told::Connected(true)).then_some(()));
        if last {
            rig.desktop.more(3);
        } else {
            std::thread::sleep(A_WHILE);
            rig.no_desktop_ever("switched off before there was a connection");
        }
        rig.open(LETTER).ready();
        rig.end();
    }
}

in_every_mode!(
    switched_while_dialling,
    a_switch_that_moves_while_the_host_is_dialled_counts,
    hw_a_switch_that_moves_while_the_host_is_dialled_counts
);

fn no_attempt_gets_through(rig: &Rig, really: bool) {
    *rig.route.refuse.lock().unwrap() = if really { u32::MAX } else { 0 };
}

fn switched_off_without_a_connection(setup: Setup) {
    let rig = Rig::connected(setup, true);
    rig.desktop.more(3);
    no_attempt_gets_through(&rig, true);
    let host = rig.host();
    host.handle.close();
    rig.told.wait("the loss", |told| (told.last() == Some(&Told::Connected(false))).then_some(()));
    // The last picture may stay for the next connection, but not once nobody
    // wants to see it.
    rig.link.set_desktop(false);
    until("the picture is gone", || rig.desktop.is_clear());
    let shown = rig.desktop.seen.len();
    no_attempt_gets_through(&rig, false);
    until("the next connection", || rig.link.connected());
    std::thread::sleep(A_WHILE);
    assert_eq!(rig.host().monitor.view(0), None, "nor is it asked for again");
    assert_eq!(rig.desktop.seen.len(), shown);
    assert!(matches!(host.view(0).state, ViewState::Running | ViewState::Stopped(_)));

    // On again without a connection: it comes with the next one.
    let before = rig.desktop.pictures().last().unwrap().key;
    no_attempt_gets_through(&rig, true);
    rig.host().handle.close();
    until("the loss", || !rig.link.connected());
    rig.link.set_desktop(true);
    assert!(rig.desktop.is_clear());
    no_attempt_gets_through(&rig, false);
    rig.desktop.first_after(before);
    rig.end();
}

in_every_mode!(
    switched_off_without_a_connection,
    a_desktop_switched_off_while_the_connection_is_down_is_cleared,
    hw_a_desktop_switched_off_while_the_connection_is_down_is_cleared
);

/// In a hurry, with nobody waiting for anything.
fn back_and_forth(setup: Setup) {
    let rig = Rig::new(setup);
    let link: &Link = &rig.link;
    for round in 0..12u64 {
        link.set_desktop(round % 2 == 0);
        link.connect(rig.route.clone(), true);
        std::thread::sleep(std::time::Duration::from_millis(round * 23 % 170));
        link.disconnect();
    }
    let before = rig.told.len();
    link.set_desktop(false);
    let pictures = rig.machine.mac.with(|world| world.source(DISPLAY).begun);
    link.connect(rig.route.clone(), false);
    rig.told.wait("a connection", |told| told[before..].contains(&Told::Connected(true)).then_some(()));
    rig.open(LETTER).ready();
    assert_eq!(rig.host().monitor.view(0), None);
    until("nothing of the desktop is left", || rig.machine.mac.with(|world| world.source(DISPLAY).running) == 0);
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).begun), pictures);
    assert!(rig.desktop.is_clear(), "its last picture went with the switch");
    rig.end();
}

in_every_mode!(
    back_and_forth,
    after_many_connections_in_a_hurry_the_last_wish_counts,
    hw_after_many_connections_in_a_hurry_the_last_wish_counts
);
