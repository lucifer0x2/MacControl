//! The hands for a window that a real Mac has, in a whole session: they check
//! every event against the window as it is at that moment. What they post is
//! noted with the window it would have gone to; the desk with the windows is
//! made up (see `support::desk`). Nothing is posted on this Mac.

use crate::in_every_mode;
use crate::support::desk::{Desk, Posted};
use crate::support::typist::{Stop, Typist};
use crate::support::window::{key, pointer};
use crate::support::{until, Rig, Setup, Window, LETTER, PAGE};
use macremote_host::session::window_input::{Act, Button};
use macremote_proto::buttons::LEFT;
use macremote_proto::{Control, ViewOnly, WindowEvent, WindowInput};
use std::time::Duration;

fn start(setup: Setup, desktop: bool) -> (Rig, Window, Desk) {
    let rig = Rig::connected(Setup { real_hands: true, ..setup }, desktop);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    let desk = rig.machine.desk.clone().unwrap();
    (rig, window, desk)
}

/// What is down on that Mac after all of this was posted.
fn held(posted: &[Posted]) -> Vec<Act> {
    let mut held: Vec<Act> = Vec::new();
    for Posted { act, .. } in posted {
        match *act {
            Act::Key { code, down, .. } => {
                held.retain(|held| !matches!(held, Act::Key { code: other, .. } if *other == code));
                held.extend(down.then_some(*act));
            }
            Act::Button { button, down, .. } => {
                held.retain(|held| !matches!(held, Act::Button { button: other, .. } if *other == button));
                held.extend(down.then_some(*act));
            }
            _ => {}
        }
    }
    held
}

fn keys(posted: &[Posted]) -> Vec<(u16, bool)> {
    let key = |posted: &Posted| if let Act::Key { code, down, .. } = posted.act { Some((code, down)) } else { None };
    posted.iter().filter_map(key).collect()
}

fn keys_sent(sent: &[WindowInput]) -> Vec<(u16, bool)> {
    let key = |input: &WindowInput| match input.event {
        WindowEvent::Key { code, down, .. } => Some((code, down)),
        _ => None,
    };
    sent.iter().filter_map(key).collect()
}

fn used_while_toggling(setup: Setup) {
    let (rig, window, desk) = start(setup, false);
    let stop = Stop::default();
    let sent = std::thread::scope(|scope| {
        let _stop = stop.at_last();
        let typist = Typist::start(scope, &window, &stop);
        for _ in 0..10 {
            rig.desktop_on();
            rig.desktop.more(2);
            rig.desktop_off();
        }
        stop.set();
        typist.sent()
    });
    until("the last key arrives", || keys(&desk.posted.all()).len() >= keys_sent(&sent).len());
    until("the button is up", || held(&desk.posted.all()).is_empty());
    let posted = desk.posted.all();
    assert_eq!(keys(&posted), keys_sent(&sent), "every key, in order");
    let clicks = posted.iter().filter(|posted| matches!(posted.act, Act::Button { down: true, .. })).count();
    let pressed = |input: &&WindowInput| matches!(input.event, WindowEvent::Pointer { buttons: LEFT, y: 0.25, .. });
    assert_eq!(clicks, sent.iter().filter(pressed).count(), "every click");
    assert!(posted.iter().all(|posted| posted.to == Some(LETTER) && !posted.locked));
    rig.end();
}

in_every_mode!(
    used_while_toggling,
    real_hands_take_all_input_while_desktop_is_toggled,
    hw_real_hands_take_all_input_while_desktop_is_toggled
);

fn another_window_takes_the_keyboard(setup: Setup) {
    let (rig, window, desk) = start(setup, true);
    window.send(key(1, true)).unwrap();
    until("a key is down", || held(&desk.posted.all()).len() == 1);
    desk.steal_focus(PAGE);
    until("the viewer hears of it", || {
        window.send(key(2, true));
        window.send(key(2, false));
        window.state().is_some_and(|state| state.control == Control::ViewOnly(ViewOnly::Behind))
    });
    until("nothing is down", || held(&desk.posted.all()).is_empty());
    let went_wrong =
        |posted: &&Posted| posted.to != Some(LETTER) && !matches!(posted.act, Act::Key { down: false, .. });
    let posted = desk.posted.all();
    assert_eq!(posted.iter().find(went_wrong), None, "only a release may go to the other window");

    // A click brings it back.
    let clicked = || {
        let down = |posted: &Posted| matches!(posted.act, Act::Button { button: Button::Left, down: true, .. });
        desk.posted.all().iter().filter(|posted| down(posted)).map(|posted| posted.to).collect::<Vec<_>>()
    };
    until("a click goes", || window.send(pointer(0.5, 0.5, LEFT)).is_some());
    window.send(pointer(0.5, 0.5, 0));
    until("it arrives", || clicked() == [Some(LETTER)]);
    window.ready();
    until("it can be typed in", || {
        window.send(key(3, true));
        window.send(key(3, false));
        keys(&desk.posted.all()).contains(&(3, true))
    });
    assert_eq!(desk.posted.all().iter().find(went_wrong), None);
    rig.end();
}

in_every_mode!(
    another_window_takes_the_keyboard,
    a_window_that_loses_the_keyboard_gets_no_keys_until_it_is_clicked,
    hw_a_window_that_loses_the_keyboard_gets_no_keys_until_it_is_clicked
);

fn a_dialog_opens(setup: Setup) {
    let (rig, window, desk) = start(setup, false);
    window.send(key(1, true)).unwrap();
    until("a key is down", || held(&desk.posted.all()).len() == 1);
    desk.set_dialog(true);
    let dialog = Control::ViewOnly(ViewOnly::Dialog);
    until("the viewer hears of it", || window.state().is_some_and(|state| state.control == dialog));
    window.send(key(1, false));
    until("what is down comes up", || held(&desk.posted.all()).is_empty());
    let before = desk.posted.len();
    for event in [key(2, true), key(2, false), pointer(0.5, 0.5, LEFT), pointer(0.5, 0.5, 0)] {
        window.send(event);
    }
    desk.set_dialog(false);
    until("the viewer hears of that too", || window.state().is_some_and(|state| state.control == Control::Allowed));
    assert_eq!(desk.posted.len(), before, "nothing goes behind a dialog that the user does not see");
    rig.end();
}

in_every_mode!(
    a_dialog_opens,
    a_window_behind_a_dialog_gets_nothing_but_releases,
    hw_a_window_behind_a_dialog_gets_nothing_but_releases
);

/// Every size is pointed at in a place of its own, as a share of the width.
fn share(geometry: u32) -> f32 {
    0.2 + 0.15 * geometry as f32
}

/// Where that place is on the desk.
fn place(geometry: u32, (width, height): (u32, u32)) -> (f64, f64) {
    (40.0 + f64::from(width) * f64::from(share(geometry)), 30.0 + f64::from(height) / 2.0)
}

fn near(at: macremote_host::window::Point, (x, y): (f64, f64)) -> bool {
    (at.x - x).abs() <= 1.0 && (at.y - y).abs() <= 1.0
}

fn pointed_at_while_it_changes(setup: Setup) {
    let (rig, window, desk) = start(setup, false);
    let stop = Stop::default();
    let first = if setup.hardware { (800, 600) } else { (160, 120) };
    let sizes = if setup.hardware { [(640, 500), (900, 500), (333, 777)] } else { [(130, 100), (180, 100), (66, 154)] };
    std::thread::scope(|scope| {
        let _stop = stop.at_last();
        // Somebody who does not care what is on screen yet: whatever the host
        // has said last, they point at that.
        let pointing = scope.spawn(|| {
            while !stop.is_set() {
                let geometry = window.state().unwrap().geometry;
                let event = pointer(share(geometry), 0.5, 0);
                window.remote.input(window.key(), WindowInput { geometry, event });
                std::thread::sleep(Duration::from_micros(300));
            }
        });
        for (geometry, size) in (1..).zip(sizes) {
            let state = window.resize(geometry, size);
            assert_eq!((state.geometry, state.points.width(), state.points.height()), (geometry, size.0, size.1));
            let there = |posted: &Posted| matches!(posted.act, Act::Move { at, .. } if near(at, place(geometry, size)));
            until("the pointer is where it was aimed", || desk.posted.with(|posted| posted.iter().any(there)));
        }
        stop.set();
        pointing.join().unwrap();
    });
    // One size after the other, and in each only what was aimed at it: never the
    // old place in the new window or the other way round.
    let mut expected = (0..).zip([first].into_iter().chain(sizes)).map(|(geometry, size)| place(geometry, size));
    let mut now = expected.next().unwrap();
    for posted in desk.posted.all() {
        let Act::Move { at, .. } = posted.act else { panic!("{posted:?}") };
        if !near(at, now) {
            now = expected.next().unwrap_or_else(|| panic!("nobody aimed at {at:?}"));
        }
        assert!(near(at, now) && posted.to == Some(LETTER), "{posted:?} where {now:?} was to come");
    }
    rig.end();
}

in_every_mode!(
    pointed_at_while_it_changes,
    the_pointer_is_refused_until_the_size_it_was_aimed_at_is_there,
    hw_the_pointer_is_refused_until_the_size_it_was_aimed_at_is_there
);

fn locked_with_keys_down(setup: Setup) {
    let (rig, window, desk) = start(setup, false);
    window.send(key(1, true)).unwrap();
    until("a click goes", || window.send(pointer(0.5, 0.5, LEFT)).is_some());
    until("both are down", || held(&desk.posted.all()).len() == 2);
    let before = desk.posted.len();
    let (news, first) = (window.news.len(), window.key());
    let stop = Stop::default();
    std::thread::scope(|scope| {
        let _stop = stop.at_last();
        let typist = Typist::start(scope, &window, &stop);
        rig.machine.mac.with(|world| world.locked = true);
        window.suspended(news);
        stop.set();
        typist.sent();
    });
    until("nothing is down", || held(&desk.posted.all()).is_empty());
    let late: Vec<Posted> = desk.posted.all()[before..].iter().filter(|posted| posted.locked).copied().collect();
    let lets_go = |act: &Act| matches!(act, Act::Key { down: false, .. } | Act::Button { down: false, .. });
    assert!(late.iter().all(|posted| lets_go(&posted.act)), "on the lock screen: {late:?}");
    rig.lock(false);
    window.screen.first_after(Some(first));
    window.ready();
    let posted = desk.posted.len();
    until("it can be typed in", || {
        window.send(key(3, true));
        window.send(key(3, false));
        desk.posted.len() > posted
    });
    rig.end();
}

in_every_mode!(
    locked_with_keys_down,
    behind_a_lock_real_hands_do_nothing_but_let_go,
    hw_behind_a_lock_real_hands_do_nothing_but_let_go
);

fn resized_with_another_result(setup: Setup) {
    let (rig, window, desk) = start(setup, false);
    // The app takes widths of whole fifties only, and is never lower than 100.
    desk.set_resized(|size| macremote_host::window::Size {
        width: (size.width / 50.0).round().max(1.0) * 50.0,
        height: size.height.max(100.0),
    });
    for (request, asked, taken) in [(1, (420, 333), (400, 333)), (2, (180, 60), (200, 100)), (3, (212, 90), (200, 100))]
    {
        let state = window.resize(request, asked);
        assert_eq!((state.points.width(), state.points.height()), taken, "{asked:?} was asked for");
        until("a picture of it", || window.in_step() == Some(state.geometry));
    }
    rig.end();
}

in_every_mode!(
    resized_with_another_result,
    real_hands_say_what_became_of_a_size_that_was_asked_for,
    hw_real_hands_say_what_became_of_a_size_that_was_asked_for
);
