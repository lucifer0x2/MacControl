//! An app on the host that takes its time to answer, with the hands that a real
//! Mac has for its window: only its own input waits for it.

use crate::in_every_mode;
use crate::support::desk::{Desk, Manners, Posted};
use crate::support::typist::{Stop, Typist};
use crate::support::window::pointer;
use crate::support::{until, Rig, Setup, Window, LETTER, PAGE};
use macremote_host::session::window_input::Act;
use macremote_host::session::ViewState;
use macremote_host::synthetic::Did;
use macremote_proto::buttons::LEFT;
use macremote_proto::InputEvent;
use macremote_viewer::net::Standby;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

const ANSWERS_AFTER: Duration = Duration::from_millis(200);

/// What others may have to wait for it: one answer, and something for the test.
/// More when many tests run at the same time, as they do by default.
fn at_most(setup: Setup) -> Duration {
    Duration::from_millis(if setup.hardware { 400 } else { 1500 })
}

fn start(setup: Setup) -> (Rig, Window, Desk) {
    let rig = Rig::connected(Setup { real_hands: true, ..setup }, true);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    rig.desktop.more(1);
    let desk = rig.machine.desk.clone().unwrap();
    (rig, window, desk)
}

fn took(what: &str, rig: &Rig, is_so: impl FnMut() -> bool, since: Instant) {
    until(what, is_so);
    let took = since.elapsed();
    println!("{:?}: {what} took {took:?}", rig.setup.mode);
    assert!(took < at_most(rig.setup), "{:?}: {what} took {took:?}", rig.setup.mode);
}

fn nobody_waits_for_it(setup: Setup, manners: Manners) {
    let stopped = |rig: &Rig, view: u16| matches!(rig.host().view(view).state, ViewState::Stopped(_));
    for round in 0..if setup.hardware { 3 } else { 1 } {
        let (rig, window, desk) = start(setup);
        let stop = Stop::default();
        std::thread::scope(|scope| {
            let _stop = stop.at_last();
            desk.set_manners(manners);
            // Behind another window, so that every click has to raise it first.
            desk.steal_focus(PAGE);
            let typist = Typist::start(scope, &window, &stop);
            std::thread::sleep(Duration::from_millis(250 + round * 70));

            let asked = Instant::now();
            rig.desktop.refuses_one.store(true, SeqCst);
            let before = rig.desktop.seen.len();
            let fresh = || rig.desktop.since(before, 1).iter().any(|picture| picture.keyframe);
            took("a key frame for Desktop", &rig, fresh, asked);

            let asked = Instant::now();
            rig.link.set_desktop(false);
            took("the end of Desktop", &rig, || stopped(&rig, 0), asked);

            let asked = Instant::now();
            rig.link.pause(false);
            took("a pause", &rig, || matches!(rig.link.standby(), Standby::On { .. }), asked);
            rig.resume();
            window.ready_again(&desk);

            let asked = Instant::now();
            window.remote.close();
            took("the end of the window", &rig, || stopped(&rig, 1), asked);
            stop.set();
            typist.sent();
        });
        rig.end();
    }
}

impl Window {
    /// It is back, and its app is busy with what the user does in it.
    fn ready_again(&self, desk: &Desk) {
        until("a picture", || self.in_step().is_some());
        let raised = desk.raised();
        desk.steal_focus(PAGE);
        let deadline = Instant::now() + Duration::from_secs(2);
        while desk.raised() == raised && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn answers_late(setup: Setup) {
    nobody_waits_for_it(setup, Manners { answers_after: ANSWERS_AFTER, rises_late: false });
}

in_every_mode!(
    answers_late,
    an_app_that_answers_late_holds_up_nobody_else,
    hw_an_app_that_answers_late_holds_up_nobody_else
);

fn does_not_come_to_the_front(setup: Setup) {
    nobody_waits_for_it(setup, Manners { answers_after: Duration::ZERO, rises_late: true });
    nobody_waits_for_it(setup, Manners { answers_after: ANSWERS_AFTER, rises_late: true });
}

in_every_mode!(
    does_not_come_to_the_front,
    a_window_that_never_comes_to_the_front_holds_up_nobody_else,
    hw_a_window_that_never_comes_to_the_front_holds_up_nobody_else
);

/// The user clicks into the window and goes on to Desktop before it is in front.
fn focus_moves_during_a_raise(setup: Setup) {
    let (rig, window, desk) = start(setup);
    for wait in [0, 20, 60, 120] {
        desk.steal_focus(PAGE);
        desk.set_manners(Manners { answers_after: Duration::from_millis(5), rises_late: true });
        let (raised, posted) = (desk.raised(), desk.posted.len());
        until("a click goes", || window.send(pointer(0.5, 0.5, LEFT)).is_some());
        until("the window is asked to the front", || desk.raised() > raised);
        std::thread::sleep(Duration::from_millis(wait));
        window.remote.set_focused(false);
        rig.link.set_desktop_focused(true);
        // The answer to this comes after the host has heard of the focus. Only
        // now is the window in front, if it is still waited for.
        rig.list();
        desk.let_rise();
        window.send(pointer(0.6, 0.6, LEFT));
        window.send(pointer(0.6, 0.6, 0));
        let event = InputEvent::Key { code: wait as u16, down: true, flags: 0 };
        rig.link.desktop_input(event);
        // What was before that has been dealt with by then.
        until("Desktop is used", || rig.machine.mac.did().contains(&Did::Desktop(event)));
        let pressed = |posted: &&Posted| matches!(posted.act, Act::Button { down: true, .. });
        let late = desk.posted.all()[posted..].iter().find(pressed).copied();
        assert_eq!(late, None, "pressed after the focus had gone, {wait} ms into the raise");

        // Back again, a click is a click.
        desk.set_manners(Manners::default());
        rig.link.set_desktop_focused(false);
        window.remote.set_focused(true);
        until("a click arrives", || {
            window.send(pointer(0.5, 0.5, LEFT));
            window.send(pointer(0.5, 0.5, 0));
            std::thread::sleep(Duration::from_millis(5));
            desk.posted.all()[posted..].iter().any(|posted| pressed(&posted) && posted.to == Some(LETTER))
        });
    }
    rig.end();
}

in_every_mode!(
    focus_moves_during_a_raise,
    a_press_is_dropped_when_the_focus_moves_before_its_window_is_in_front,
    hw_a_press_is_dropped_when_the_focus_moves_before_its_window_is_in_front
);
