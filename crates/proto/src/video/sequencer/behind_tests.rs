//! When the picture is too far behind.

use super::tests::{asked, shown, stopped, timing, whole, wire, DELTA, KEY, RECOVERY};
use super::*;

/// A sequencer that has shown frames 0 and 1 on time.
fn running() -> Sequencer {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    assert_eq!(shown(&s.poll(0)), [0]);
    whole(&mut s, 33, 1, &wire(1, DELTA, 0));
    assert_eq!(shown(&s.poll(33)), [1]);
    s
}

#[test]
fn a_frame_that_takes_long_is_waited_for_until_it_is_too_late() {
    let mut s = running();
    let frame = wire(2, DELTA, 0);
    s.on_stream(66, 2);
    s.on_data(66, 2, &frame[..40]);
    // Captured at 66 ms: 149 ms late at 215 ms.
    assert!(s.poll(215).is_empty());
    assert_eq!(s.poll(216), [Step::Recover { from: 3 }]);
    assert!(s.poll(300).is_empty(), "asked a moment ago");
    // It arrives after all, before the host's answer: shown, it costs nothing.
    s.on_data(310, 2, &frame[40..]);
    s.on_end(2);
    assert_eq!(shown(&s.poll(310)), [2]);
}

#[test]
fn the_hosts_answer_replaces_what_was_late() {
    let mut s = running();
    s.on_stream(66, 2);
    s.on_data(66, 2, &wire(2, DELTA, 0)[..40]);
    whole(&mut s, 100, 3, &wire(3, DELTA, 0));
    assert_eq!(asked(&s.poll(216)), [4]);
    // The host abandons what it had sent and sends a recovery frame.
    s.on_reset(2);
    let steps = s.poll(240);
    assert!(asked(&steps).is_empty(), "asked a moment ago");
    assert!(shown(&steps).is_empty());
    whole(&mut s, 290, 4, &wire(9, RECOVERY, 9));
    assert_eq!(shown(&s.poll(290)), [9]);
    assert_eq!(s.take_lost(), 7);
}

#[test]
fn frames_shown_late_ask_the_host_to_skip_ahead_and_its_answer_goes_first() {
    let mut s = running();
    // After an outage frames 2 to 4 arrive whole, one after the other, 400 ms late.
    whole(&mut s, 466, 2, &wire(2, DELTA, 0));
    let steps = s.poll(466);
    assert_eq!((shown(&steps), asked(&steps)), (vec![2], vec![3]));
    whole(&mut s, 470, 3, &wire(3, DELTA, 0));
    let steps = s.poll(470);
    assert_eq!(steps.len(), 1, "shown, and not asked again: {steps:?}");
    // Frame 4 and the recovery frame are whole at the same moment.
    whole(&mut s, 540, 4, &wire(4, DELTA, 0));
    whole(&mut s, 540, 5, &wire(16, RECOVERY, 16));
    assert_eq!(shown(&s.poll(540)), [16]);
    assert_eq!(s.take_lost(), 12);
    // Back on time: nothing more is asked.
    whole(&mut s, 580, 6, &wire(17, DELTA, 16));
    assert_eq!(shown(&s.poll(580)), [17]);
    assert!(s.poll(900).is_empty());
}

#[test]
fn a_late_frame_gives_way_to_a_key_frame_that_is_on_its_way() {
    let mut s = running();
    s.on_stream(66, 2);
    s.on_data(66, 2, &wire(2, DELTA, 0)[..40]);
    let key = wire(3, KEY, 3);
    s.on_stream(100, 3);
    s.on_data(100, 3, &key[..40]);
    let steps = s.poll(216);
    assert_eq!(stopped(&steps), [2], "so the key frame's packets need not wait for it");
    assert!(asked(&steps).is_empty());
    s.on_data(230, 3, &key[40..]);
    s.on_end(3);
    assert_eq!(shown(&s.poll(230)), [3]);
}

#[test]
fn a_key_frame_is_never_given_up_for_being_late() {
    let mut s = running();
    let key = wire(2, KEY, 2);
    s.on_stream(66, 2);
    s.on_data(66, 2, &key[..40]);
    assert!(s.poll(1_000).is_empty());
    s.on_data(1_200, 2, &key[40..]);
    s.on_end(2);
    assert_eq!(shown(&s.poll(1_200)), [2]);
}

#[test]
fn a_stream_without_a_header_is_judged_by_the_frames_after_it_or_by_its_age() {
    let mut s = running();
    s.on_stream(70, 2);
    assert!(s.poll(219).is_empty());
    assert_eq!(asked(&s.poll(220)), [2], "150 ms after it was heard of");

    let mut s = running();
    s.on_stream(100, 2);
    whole(&mut s, 100, 3, &wire(3, DELTA, 0));
    // Frame 3 was captured at 99 ms, and frame 2 before it.
    assert!(s.poll(248).is_empty());
    assert_eq!(asked(&s.poll(249)), [4]);
}

#[test]
fn it_waits_as_long_as_time_alone_can_make_it_ask() {
    let mut s = running();
    assert!(!s.waiting());
    // Two frames come 400 ms late. After the first it asks, after the second
    // it is too early to ask again, so it has to look at the clock.
    whole(&mut s, 466, 2, &wire(2, DELTA, 0));
    assert_eq!(asked(&s.poll(466)), [3]);
    assert!(!s.waiting());
    whole(&mut s, 470, 3, &wire(3, DELTA, 0));
    assert_eq!(shown(&s.poll(470)), [3]);
    assert!(s.waiting());
    assert_eq!(s.poll(666), [Step::Recover { from: 4 }]);
    assert!(!s.waiting());
    // The same while a frame is on its way, and once its chain is broken.
    s.on_stream(670, 4);
    assert!(s.waiting());
    s.on_reset(4);
    assert!(s.poll(670).is_empty());
    assert!(s.waiting());
    assert_eq!(s.poll(900), [Step::Recover { from: 4 }]);
    assert!(s.waiting(), "until the answer is there");
}
