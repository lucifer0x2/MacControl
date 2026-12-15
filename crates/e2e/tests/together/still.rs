//! A host's Mac on which nothing moves. There is one picture after each start
//! and each change, so whoever drops that one, or asks for another too late,
//! leaves the user with nothing or with something old.

use crate::in_every_mode;
use crate::support::{until, Rig, Setup, LETTER, PAGE};
use macremote_host::stage::Points;
use macremote_host::synthetic::DISPLAY;

fn every_start(setup: Setup) {
    let rig = Rig::connected(Setup { still: true, ..setup }, true);
    rig.is_up_to_date(&rig.desktop, DISPLAY, "connected");
    let window = rig.open(LETTER);
    rig.is_up_to_date(&window.screen, LETTER, "opened");
    for round in 0..10 {
        let before = rig.desktop.latest().unwrap().key;
        rig.desktop_off();
        until("the picture is gone", || rig.desktop.is_clear());
        rig.link.set_desktop(true);
        rig.desktop.first_after(before);
        rig.is_up_to_date(&rig.desktop, DISPLAY, &format!("switched on again, round {round}"));
        rig.is_up_to_date(&window.screen, LETTER, "Desktop was toggled");
    }
    rig.lock(true);
    until("the window is gone", || window.screen.is_clear());
    rig.lock(false);
    rig.is_up_to_date(&window.screen, LETTER, "unlocked");
    rig.pause();
    until("both are gone", || window.screen.is_clear() && rig.desktop.is_clear());
    rig.resume();
    rig.is_up_to_date(&window.screen, LETTER, "after a break");
    rig.is_up_to_date(&rig.desktop, DISPLAY, "after a break");

    let before = rig.desktop.latest().unwrap().key;
    rig.host().handle.close();
    rig.desktop.first_after(before);
    rig.is_up_to_date(&rig.desktop, DISPLAY, "connected again");
    let window = rig.open(PAGE);
    rig.is_up_to_date(&window.screen, PAGE, "opened over the next connection");
    rig.end();
}

in_every_mode!(every_start, a_still_picture_is_there_after_every_start, hw_a_still_picture_is_there_after_every_start);

fn every_size(setup: Setup) {
    let rig = Rig::connected(Setup { still: true, ..setup }, false);
    let window = rig.open(LETTER);
    window.ready();
    let sizes = if setup.hardware { [(640, 500), (900, 520), (334, 778)] } else { [(130, 100), (180, 110), (66, 154)] };
    for (request, size) in (1..).zip(sizes.repeat(2)) {
        // By the viewer and by the host in turn.
        if request % 2 == 0 {
            window.resize(request, size);
        } else {
            rig.machine.mac.with(|world| {
                let points = Points { width: size.0.into(), height: size.1.into() };
                world.windows.get_mut(&LETTER).unwrap().points = points;
            });
            let is = |points: macremote_proto::Size| (points.width(), points.height()) == size;
            until("the viewer hears of it", || window.state().is_some_and(|state| is(state.points)));
        }
        until("a picture in the new size", || window.in_step().is_some());
        rig.is_up_to_date(&window.screen, LETTER, &format!("{size:?}"));
    }
    // A window that is larger than there is room for here, and then is not.
    window.resize(50, (800, 600));
    for height in [720, 1200] {
        window.remote.set_covered(height / 3 * 4, height);
        until("a picture with as many pixels as there is room for", || {
            window.screen.latest().is_some_and(|picture| picture.size.1 == u32::from(height))
        });
        rig.is_up_to_date(&window.screen, LETTER, "another resolution");
    }
    rig.end();
}

in_every_mode!(
    every_size,
    a_still_window_is_there_in_every_size_it_takes,
    hw_a_still_window_is_there_in_every_size_it_takes
);
