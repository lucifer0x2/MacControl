//! Windows of apps that answer slowly or not at all, through the thread that
//! does all input: nobody else may have to wait for them.

use super::rig::*;
use super::*;
use crate::window::fake::{Fake, World, DRAFT, FOR_EVER, OTHER};
use macremote_proto::buttons::LEFT;
use std::sync::mpsc;

/// What StopView, a pause and the like may take: one answer of an app, which
/// comes within 250 ms or not at all, and some for the threads.
const IN_TIME: Duration = Duration::from_millis(300);

/// A window of an app that needs 200 ms for every answer, behind another one
/// that it never gets in front of. A key is down in it, and a press waits for it
/// to come to the front.
fn waiting_for_a_busy_app() -> Test {
    let (covered, cover) = mpsc::channel::<()>();
    let test = Test::new(move || {
        let mut fake = Fake::slow(World::new(), Duration::from_millis(200));
        fake.raising = (0, |_, _| {});
        fake.before = Box::new(move |_, world| {
            if cover.try_recv().is_ok() {
                world.raise(DRAFT);
            }
        });
        fake
    });
    test.typing.focus(Some(WINDOW));
    test.key(1, true);
    assert_eq!(test.next().2, typed(1, true));
    covered.send(()).unwrap();
    test.pointer(0.5, LEFT, 1);
    std::thread::sleep(Duration::from_millis(350));
    test
}

/// While somebody else waits for the input thread, the reader thread goes on.
fn reader_goes_on<T: Send>(test: &Test, waits: impl FnOnce() -> T + Send) -> Duration {
    std::thread::scope(|scope| {
        let began = Instant::now();
        let waiting = scope.spawn(move || {
            waits();
            began.elapsed()
        });
        std::thread::sleep(Duration::from_millis(20));
        let asked = Instant::now();
        test.typing.focus(Some(DESKTOP));
        assert!(asked.elapsed() < Duration::from_millis(50), "the reader was held up for {:?}", asked.elapsed());
        waiting.join().unwrap()
    })
}

#[test]
fn a_view_of_a_busy_app_stops_in_time_and_has_let_go_then() {
    let test = waiting_for_a_busy_app();
    let took = reader_goes_on(&test, || test.typing.close(WINDOW));
    assert!(took < IN_TIME, "it took {took:?}");
    let (at, _, act) = test.done.try_recv().expect("the key was let go before `close` returned");
    assert_eq!(act, typed(1, false));
    assert!(at.elapsed() < IN_TIME);
    test.desktop_key(7);
    let (_, view, act) = test.next();
    assert_eq!((view, act), (DESKTOP, typed(7, true)));
}

#[test]
fn a_view_stops_in_time_also_while_its_window_is_to_come_to_the_front_for_the_focus() {
    for after in [100, 300, 450] {
        let test = Test::new(|| {
            let mut world = World::new();
            world.keyboard = Some(OTHER);
            Fake { raising: (0, |_, _| {}), ..Fake::slow(world, Duration::from_millis(200)) }
        });
        test.typing.focus(Some(WINDOW));
        std::thread::sleep(Duration::from_millis(after));
        let began = Instant::now();
        test.typing.close(WINDOW);
        assert!(began.elapsed() < IN_TIME, "it took {:?} after {after} ms", began.elapsed());
    }
}

#[test]
fn a_view_stops_in_time_while_a_key_or_a_click_waits_for_a_hung_app() {
    for after in [100, 400, 900, 1600] {
        for click in [false, true] {
            let test = Test::new(|| Fake { hangs: FOR_EVER, ..Fake::slow(World::new(), Duration::ZERO) });
            test.typing.focus(Some(WINDOW));
            if click {
                test.pointer(0.5, LEFT, 1);
            } else {
                test.key(1, true);
            }
            std::thread::sleep(Duration::from_millis(after));
            let began = Instant::now();
            test.typing.close(WINDOW);
            assert!(began.elapsed() < IN_TIME, "it took {:?} after {after} ms", began.elapsed());
            assert!(test.done.try_recv().is_err(), "nothing was done");
        }
    }
}

#[test]
fn a_pause_does_not_wait_for_a_busy_app() {
    let test = waiting_for_a_busy_app();
    let began = Instant::now();
    test.typing.pause();
    assert!(began.elapsed() < IN_TIME, "it took {:?}", began.elapsed());
    assert_eq!(test.done.try_recv().map(|(_, _, act)| act), Ok(typed(1, false)));
}

#[test]
fn the_next_view_does_not_wait_for_a_busy_app() {
    let test = waiting_for_a_busy_app();
    let began = Instant::now();
    test.typing.focus(Some(DESKTOP));
    test.desktop_key(7);
    assert_eq!(test.next().2, typed(1, false));
    let (at, view, act) = test.next();
    assert_eq!((view, act), (DESKTOP, typed(7, true)));
    assert!(at - began < IN_TIME, "it took {:?}", at - began);
}

#[test]
fn a_press_that_waits_for_its_window_is_not_done_once_the_focus_has_gone() {
    let test = Test::new(|| {
        let mut world = World::new();
        world.cover();
        // In front after 300 ms.
        Fake { raising: (30, World::raise), ..Fake::slow(world, Duration::ZERO) }
    });
    test.typing.focus(Some(WINDOW));
    test.pointer(0.5, LEFT, 1);
    std::thread::sleep(Duration::from_millis(100));
    test.typing.focus(Some(DESKTOP));
    assert_eq!(test.rest(), [], "neither the press nor its release");
}

#[test]
fn a_window_that_opens_after_the_focus_has_gone_stays_where_it_is() {
    let (opening, opens) = mpsc::channel();
    let (go, goes) = mpsc::channel::<()>();
    let (raised, raises) = mpsc::channel();
    let test = Test::new(|| Fake::new(World::new()));
    test.typing.focus(Some(WINDOW));
    test.open(move || {
        opening.send(()).unwrap();
        goes.recv().unwrap();
        let mut world = World::new();
        world.raise(DRAFT);
        let mut fake = Fake::new(world);
        fake.before = Box::new(move |_, _| _ = raised.send(()));
        fake
    });
    opens.recv_timeout(SOON).unwrap();
    test.typing.focus(Some(DESKTOP));
    go.send(()).unwrap();
    test.desktop_key(7);
    assert_eq!(test.next().2, typed(7, true));
    assert!(raises.try_recv().is_err(), "nothing was even asked about it");
}

#[test]
fn a_window_of_a_hung_app_does_not_hold_up_typing_elsewhere() {
    let test = Test::new(|| Fake { hangs: FOR_EVER, ..Fake::slow(World::new(), Duration::ZERO) });
    test.typing.focus(Some(DESKTOP));
    let mut worst = Duration::ZERO;
    for code in 0..300 {
        let sent = Instant::now();
        test.desktop_key(code);
        worst = worst.max(test.next().0 - sent);
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("the slowest of 300 keys took {worst:?}");
    assert!(worst < Duration::from_millis(50), "{worst:?}");
}

#[test]
fn a_window_without_the_focus_is_still_looked_after_when_it_is_quiet() {
    let (asked, asks) = mpsc::channel();
    let test = Test::new(move || {
        let mut world = World::new();
        world.keyboard = Some(OTHER);
        let mut fake = Fake::slow(world, Duration::ZERO);
        fake.before = Box::new(move |_, _| _ = asked.send(()));
        fake
    });
    test.typing.focus(Some(DESKTOP));
    for _ in 0..3 {
        asks.recv_timeout(SOON).expect("it is looked at");
    }
}
