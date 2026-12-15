//! Input that has waited for a slow app: what is made one, what is dropped, and
//! what becomes of a line that is typed meanwhile.

use super::rig::*;
use super::*;
use crate::window::fake::{Fake, World};
use crate::window::Point;
use macremote_proto::buttons::LEFT;
use std::sync::mpsc::{self, Sender};

#[test]
fn a_click_does_not_wait_behind_every_move_before_it() {
    let test = Test::new(|| Fake::slow(World::new(), Duration::from_millis(20)));
    test.typing.focus(Some(WINDOW));
    for step in 0..240u16 {
        test.pointer(f32::from(step) / 300.0, 0, 0);
        std::thread::sleep(Duration::from_micros(8333));
    }
    let clicked = Instant::now();
    test.pointer(0.9, LEFT, 1);
    test.pointer(0.9, 0, 1);
    let at = loop {
        if let (at, _, Act::Button { down: true, .. }) = test.next() {
            break at;
        }
    };
    println!("the click was posted {:?} after it was sent", at - clicked);
    assert!(at - clicked < Duration::from_millis(250), "{:?}", at - clicked);
}

/// Holds the input thread up for as long as it is told, once.
fn holding_up() -> (Test, Sender<Duration>) {
    let (hold, holds) = mpsc::channel::<Duration>();
    let test = Test::new(move || {
        let mut fake = Fake::slow(World::new(), Duration::ZERO);
        fake.before = Box::new(move |_, _| {
            if let Ok(time) = holds.try_recv() {
                std::thread::sleep(time);
            }
        });
        fake
    });
    (test, hold)
}

#[test]
fn what_a_busy_app_held_up_for_too_long_is_not_done_but_what_is_held_is_let_go() {
    let (test, hold) = holding_up();
    test.typing.focus(Some(WINDOW));
    test.key(1, true);
    test.pointer(0.5, LEFT, 1);
    assert_eq!(test.next().2, typed(1, true));
    let press = |down, x, by| Act::Button {
        button: Button::Left,
        down,
        at: Point { x: 100.0 + f64::from(x) * 399.0, y: 249.5 },
        by,
        clicks: 1,
    };
    assert_eq!(test.next().2, press(true, 0.5f32, (299, 249)));
    hold.send(Duration::from_millis(2300)).unwrap();
    test.key(2, true);
    test.key(1, false);
    test.key(3, true);
    test.key(3, false);
    test.window(WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 5.0, precise: true, phase: ScrollPhase::None });
    test.pointer(0.6, 0, 1); // lets go
    test.pointer(0.7, LEFT, 1); // a press that is too late
    test.pointer(0.8, LEFT, 0); // and the drag after it
    test.pointer(0.8, 0, 1);
    std::thread::sleep(Duration::from_millis(2500));
    test.key(4, true);
    test.key(4, false);
    assert_eq!(test.rest(), [typed(1, false), press(false, 0.6f32, (0, 0)), typed(4, true), typed(4, false)]);
}

const LINE: &str = "rm -rf ./build/cache/old-things/of-last-week\r";

/// Types a line at 25 keys a second. Returns what arrived of it.
fn type_a_line(fake: impl FnOnce() -> Fake + Send + 'static) -> String {
    let test = Test::new(fake);
    test.typing.focus(Some(WINDOW));
    for code in 0..LINE.len() as u16 {
        test.key(code, true);
        test.key(code, false);
        std::thread::sleep(Duration::from_millis(40));
    }
    let more = || test.done.recv_timeout(Duration::from_millis(2500)).ok();
    let arrived = std::iter::from_fn(more).filter_map(|(_, _, act)| match act {
        Act::Key { code, down: true, .. } => LINE[usize::from(code)..].chars().next(),
        _ => None,
    });
    arrived.collect()
}

#[test]
fn a_line_arrives_whole_from_an_app_that_hangs_for_a_moment() {
    for (from, time) in [(0, 300), (500, 600), (900, 1200)] {
        let hangs = (Duration::from_millis(from), Duration::from_millis(time));
        let arrived = type_a_line(move || Fake { hangs, ..Fake::slow(World::new(), Duration::from_millis(1)) });
        println!("hangs after {from} ms for {time} ms: {arrived:?}");
        assert_eq!(arrived, LINE);
    }
}

#[test]
fn a_line_loses_its_end_and_never_its_middle_in_an_app_that_is_too_slow() {
    let hangs = (Duration::from_millis(900), Duration::from_secs(4));
    for (answers, hangs) in
        [(1, hangs), (100, (Duration::ZERO, Duration::ZERO)), (200, (Duration::ZERO, Duration::ZERO))]
    {
        let arrived = type_a_line(move || Fake { hangs, ..Fake::slow(World::new(), Duration::from_millis(answers)) });
        println!("{answers} ms an answer, hangs {hangs:?}: {arrived:?}");
        assert!(LINE.starts_with(&arrived) && !arrived.is_empty());
        assert!(!arrived.ends_with('\r'), "a command without its end was sent off");
    }
}

#[test]
fn a_click_does_not_wait_behind_scrolling_and_none_of_that_is_lost() {
    let test = Test::new(|| Fake::slow(World::new(), Duration::from_millis(30)));
    test.typing.focus(Some(WINDOW));
    for _ in 0..240 {
        test.window(WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 3.0, precise: true, phase: ScrollPhase::None });
        std::thread::sleep(Duration::from_micros(8333));
    }
    let clicked = Instant::now();
    test.pointer(0.5, LEFT, 1);
    let mut scrolled = 0.0;
    let at = loop {
        match test.next() {
            (at, _, Act::Button { down: true, .. }) => break at,
            (_, _, Act::Scroll { dy, .. }) => scrolled += dy,
            _ => {}
        }
    };
    println!("the click was posted {:?} after it was sent, {scrolled} of 720 scrolled", at - clicked);
    assert_eq!(scrolled, 720.0);
    assert!(at - clicked < Duration::from_millis(250), "{:?}", at - clicked);
}

#[test]
fn what_waited_for_a_paste_is_not_too_late() {
    let (test, _hold) = holding_up();
    test.typing.focus(Some(WINDOW));
    test.coming.announced();
    let command = 0x10_0000;
    test.window(WindowEvent::Key { code: 9, down: true, flags: command });
    test.window(WindowEvent::Key { code: 9, down: false, flags: command });
    test.key(36, true);
    test.key(36, false);
    std::thread::sleep(Duration::from_millis(1300));
    test.coming.done(test.coming.received().unwrap());
    let paste = [true, false].map(|down| Act::Key { code: 9, down, flags: command });
    assert_eq!(test.rest(), [paste[0], paste[1], typed(36, true), typed(36, false)]);
}
