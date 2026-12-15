//! Desktop and a window at the same time, over one connection.

use crate::in_every_mode;
use crate::support::typist::{arrived, held, Held, Stop, Typist};
use crate::support::{until, Rig, Setup, LETTER, PAGE};
use macremote_host::synthetic::Did;
use macremote_proto::InputEvent;
use std::time::Duration;

fn both_update(setup: Setup) {
    for desktop_first in [true, false] {
        let rig = Rig::connected(setup, desktop_first);
        let window = rig.open(LETTER);
        window.ready();
        rig.desktop_on();
        rig.desktop.more(1);
        let (desktop_from, window_from) = (rig.desktop.seen.len(), window.screen.seen.len());
        // Each goes on while the other does: neither waits for the other's end.
        let desktop = rig.desktop.since(desktop_from, 30);
        let letter = window.screen.since(window_from, 30);
        let (begin, end) = (desktop[0].at.max(letter[0].at), desktop[29].at.min(letter[29].at));
        assert!(begin < end, "they take turns in stretches: {begin:?}, {end:?}");
        let within = |pictures: &[crate::support::screen::Picture]| {
            pictures.iter().filter(|picture| (begin..=end).contains(&picture.at)).count()
        };
        assert!(within(&desktop) >= 10 && within(&letter) >= 10, "{} and {}", within(&desktop), within(&letter));
        assert_eq!(rig.route.hosts.len(), 1, "one connection");
        // `end` reads every mark: none of one ever got into the other.
        rig.end();
    }
}

in_every_mode!(both_update, desktop_and_a_window_update_together, hw_desktop_and_a_window_update_together);

fn only_the_focused_one_is_heard(setup: Setup) {
    let rig = Rig::connected(setup, true);
    let window = rig.open(PAGE);
    window.ready();
    rig.desktop.more(1);
    let stop = Stop::default();
    let did = || rig.machine.mac.did();
    std::thread::scope(|scope| {
        let _stop = stop.at_last();
        let typist = Typist::start(scope, &window, &stop);
        // Somebody types into Desktop all the time too.
        let pecking = scope.spawn(|| {
            for code in (0..40).cycle() {
                for down in [true, false] {
                    rig.link.desktop_input(InputEvent::Key { code, down, flags: 0 });
                }
                std::thread::sleep(Duration::from_millis(2));
                if stop.is_set() {
                    return;
                }
            }
        });
        let for_desktop = |did: &[Did]| did.iter().filter(|did| matches!(did, Did::Desktop(_))).count();
        for _ in 0..10 {
            let before = for_desktop(&did());
            rig.link.set_desktop_focused(true);
            window.remote.set_focused(false);
            until("Desktop is used", || for_desktop(&did()) >= before + 10);
            let before = arrived(&did(), PAGE).len();
            rig.link.set_desktop_focused(false);
            window.remote.set_focused(true);
            until("the window is used", || arrived(&did(), PAGE).len() >= before + 10);
        }
        window.remote.set_focused(false);
        until("nobody is used", || matches!(did().last(), Some(Did::WindowLetGo(PAGE))));
        stop.set();
        typist.sent();
        pecking.join().unwrap();
    });
    check_turns(&did());
    assert_eq!(held(&did()), Held::default());
    rig.end();
}

/// Each lets go before the other one begins.
fn check_turns(did: &[Did]) {
    #[derive(Debug, PartialEq)]
    enum Turn {
        Nobody,
        Desktop,
        Window,
    }
    let mut turn = Turn::Nobody;
    for (index, did) in did.iter().enumerate() {
        let next = match did {
            Did::Desktop(_) => Turn::Desktop,
            Did::Window(PAGE, _) | Did::FocusGained(PAGE) => Turn::Window,
            Did::DesktopLetGo | Did::WindowLetGo(PAGE) => Turn::Nobody,
            other => panic!("{other:?} at {index}"),
        };
        assert!(next == turn || next == Turn::Nobody || turn == Turn::Nobody, "{next:?} during {turn:?}, at {index}");
        turn = next;
    }
}

in_every_mode!(
    only_the_focused_one_is_heard,
    of_two_views_only_the_one_with_the_focus_is_heard,
    hw_of_two_views_only_the_one_with_the_focus_is_heard
);
