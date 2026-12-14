//! When the assembler gives frames up and how it gets the picture back.

use super::tests::{asked, cut, feed, shown, timing, DELTA, KEY};
use super::*;

const RECOVERY: FrameKind = FrameKind::Recovery;

#[test]
fn an_overdue_frame_is_given_up_with_all_that_builds_on_it() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    a.poll(0);
    feed(&mut a, 33, &cut(1, DELTA, 0, 3)[..1]);
    feed(&mut a, 66, &cut(2, DELTA, 0, 1));
    let mut events = Vec::new();
    for now in 33..140 {
        events.extend(a.poll(now));
    }
    assert!(shown(&events).is_empty());
    assert_eq!(events.last(), Some(&Event::Recover { from: 3 }));
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Recover { .. })).count(), 1);

    // More of the dead chain is ignored; the recovery frame and what follows it are shown.
    feed(&mut a, 140, &cut(3, DELTA, 0, 1));
    assert!(a.poll(140).is_empty());
    feed(&mut a, 150, &cut(4, RECOVERY, 4, 1));
    feed(&mut a, 151, &cut(5, DELTA, 4, 1));
    assert_eq!(shown(&a.poll(151)), [4, 5]);
    assert_eq!(a.take_counts(), (3, 0));
}

#[test]
fn a_recovery_frame_lost_whole_is_found_through_the_frames_after_it() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    a.poll(0);
    feed(&mut a, 33, &cut(1, DELTA, 0, 2)[..1]);
    let mut events = Vec::new();
    for now in 33..170 {
        events.extend(a.poll(now));
    }
    assert_eq!(events.last(), Some(&Event::Recover { from: 2 }));
    // Frame 2 is the recovery frame and never arrives; frame 3 names it.
    feed(&mut a, 170, &cut(3, DELTA, 2, 1));
    assert_eq!(a.poll(170), [Event::Resend { frame: 2, fragments: vec![] }]);
    feed(&mut a, 190, &cut(2, RECOVERY, 2, 1));
    assert_eq!(shown(&a.poll(190)), [2, 3]);
}

#[test]
fn a_recovery_nothing_comes_of_is_asked_for_again() {
    let mut a = Assembler::new(timing());
    // Nothing at all at the start of a session: ask for the first frame.
    assert!(a.poll(0).is_empty());
    assert!(a.poll(199).is_empty());
    assert_eq!(a.poll(200), [Event::Recover { from: 0 }]);
    assert!(a.poll(399).is_empty());
    assert_eq!(a.poll(400), [Event::Recover { from: 0 }]);
    feed(&mut a, 410, &cut(0, KEY, 0, 1));
    assert_eq!(shown(&a.poll(410)), [0]);
    assert!(a.poll(5_000).is_empty());
}

#[test]
fn a_frame_that_takes_far_too_long_is_given_up_even_while_it_arrives() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    a.poll(0);
    let slow = cut(1, DELTA, 0, 100);
    let mut events = Vec::new();
    for (index, datagram) in slow.iter().enumerate().take(90) {
        let now = 10 + index as u64 * 5;
        feed(&mut a, now, std::slice::from_ref(datagram));
        events.extend(a.poll(now));
    }
    assert_eq!(asked(&events), [Event::Recover { from: 2 }]);
    assert!(shown(&events).is_empty());
}

#[test]
fn a_run_of_frames_lost_whole_is_skipped_instead_of_asked_for() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    a.poll(0);
    // Two frames lost whole are still worth having.
    feed(&mut a, 99, &cut(3, DELTA, 0, 1));
    let events = a.poll(99);
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|e| matches!(e, Event::Resend { fragments, .. } if fragments.is_empty())));
    feed(&mut a, 120, &cut(1, DELTA, 0, 1));
    feed(&mut a, 120, &cut(2, DELTA, 0, 1));
    assert_eq!(shown(&a.poll(120)), [1, 2, 3]);
    // Three are not: the picture restarts from a new frame.
    feed(&mut a, 400, &cut(7, DELTA, 0, 1));
    assert_eq!(a.poll(400), [Event::Recover { from: 8 }]);
    assert_eq!(a.take_counts(), (4, 2));
}

#[test]
fn far_too_many_unfinished_frames_are_dropped_together() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    a.poll(0);
    // Frame 1 never completes while hundreds follow within a few milliseconds.
    feed(&mut a, 1, &cut(1, DELTA, 0, 2)[..1]);
    for number in 2..400 {
        feed(&mut a, 2, &cut(number, DELTA, 0, 1));
    }
    let events = a.poll(3);
    assert!(events.contains(&Event::Recover { from: 400 }), "{:?}", asked(&events));
    feed(&mut a, 20, &cut(400, RECOVERY, 400, 1));
    assert_eq!(shown(&a.poll(20)), [400]);
}
