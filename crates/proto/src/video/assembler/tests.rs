use super::*;
use crate::video::fragment::{parse, split, FRAGMENT_HEADER_LEN};

pub(super) const KEY: FrameKind = FrameKind::Key;
pub(super) const DELTA: FrameKind = FrameKind::Delta;

/// Fixed waits, so the tests do not move with the defaults.
pub(super) fn timing() -> Timing {
    Timing {
        tail_wait_ms: 15,
        resend_repeat_ms: 30,
        stall_ms: 100,
        give_up_ms: 400,
        recover_repeat_ms: 200,
        behind_ms: 200,
    }
}

fn info(number: u32, kind: FrameKind, chain: u32) -> FrameInfo {
    FrameInfo { number, chain, capture_us: number as u64 * 33_333, kind, confirm: false }
}

fn body(number: u32, fragments: usize) -> Vec<u8> {
    (0..fragments * 100).map(|i| (i as u32 + number) as u8).collect()
}

/// The datagrams of a frame of `fragments` fragments of 100 bytes.
pub(super) fn cut(number: u32, kind: FrameKind, chain: u32, fragments: usize) -> Vec<Vec<u8>> {
    split(&info(number, kind, chain), &body(number, fragments), 100 + FRAGMENT_HEADER_LEN)
}

pub(super) fn feed(assembler: &mut Assembler, now_ms: u64, datagrams: &[Vec<u8>]) {
    for datagram in datagrams {
        assembler.on_fragment(now_ms, &parse(datagram).unwrap());
    }
}

pub(super) fn shown(events: &[Event]) -> Vec<u32> {
    events.iter().filter_map(|e| if let Event::Frame(f) = e { Some(f.info.number) } else { None }).collect()
}

pub(super) fn asked(events: &[Event]) -> Vec<Event> {
    events.iter().filter(|e| !matches!(e, Event::Frame(_))).cloned().collect()
}

#[test]
fn frames_that_arrive_whole_come_out_in_order_and_nothing_is_asked() {
    let mut a = Assembler::new(timing());
    assert!(a.waiting(), "for the first frame, which it may have to ask for");
    feed(&mut a, 0, &cut(0, KEY, 0, 3));
    feed(&mut a, 1, &cut(1, DELTA, 0, 1));
    feed(&mut a, 2, &cut(2, DELTA, 0, 2));
    let events = a.poll(2);
    assert_eq!(shown(&events), [0, 1, 2]);
    assert!(asked(&events).is_empty());
    let Event::Frame(first) = &events[0] else { panic!() };
    assert_eq!((first.body.clone(), first.repaired), (body(0, 3), false));
    assert_eq!(a.take_counts(), (0, 0));
    assert!(!a.waiting());
    assert!(a.poll(500).is_empty(), "a quiet, intact stream needs nothing");
}

#[test]
fn a_hole_inside_a_frame_is_asked_for_at_once_and_again_after_a_while() {
    let mut a = Assembler::new(timing());
    let frame = cut(0, KEY, 0, 4);
    feed(&mut a, 0, &[frame[0].clone(), frame[2].clone()]);
    assert_eq!(a.poll(0), [Event::Resend { frame: 0, fragments: vec![1] }]);
    assert!(a.poll(10).is_empty(), "the end may still be on its way, the hole was just asked for");
    // Quiet for 15 ms: the end is lost too. The hole is not repeated yet.
    assert_eq!(a.poll(15), [Event::Resend { frame: 0, fragments: vec![3] }]);
    assert_eq!(a.poll(30), [Event::Resend { frame: 0, fragments: vec![1] }]);
    feed(&mut a, 40, &[frame[1].clone(), frame[3].clone()]);
    let events = a.poll(40);
    assert_eq!(shown(&events), [0]);
    let Event::Frame(repaired) = &events[0] else { panic!() };
    assert!(repaired.repaired);
    assert_eq!(repaired.body, body(0, 4));
    assert_eq!(a.take_counts(), (0, 1));
}

#[test]
fn a_frame_waits_for_the_one_before_it_whose_end_is_then_known_lost() {
    let mut a = Assembler::new(timing());
    let first = cut(0, KEY, 0, 3);
    feed(&mut a, 0, &first[..2]);
    assert!(a.poll(1).is_empty());
    feed(&mut a, 2, &cut(1, DELTA, 0, 1));
    assert_eq!(a.poll(2), [Event::Resend { frame: 0, fragments: vec![2] }]);
    feed(&mut a, 20, &first[2..]);
    assert_eq!(shown(&a.poll(20)), [0, 1]);
}

#[test]
fn a_frame_lost_whole_is_asked_for_as_a_whole() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    assert_eq!(shown(&a.poll(0)), [0]);
    feed(&mut a, 66, &cut(2, DELTA, 0, 2));
    assert_eq!(a.poll(66), [Event::Resend { frame: 1, fragments: vec![] }]);
    // Its first fragment arriving does not make the others overdue at once.
    let lost = cut(1, DELTA, 0, 3);
    feed(&mut a, 80, &lost[..1]);
    assert!(a.poll(80).is_empty());
    feed(&mut a, 82, &lost[1..]);
    assert_eq!(shown(&a.poll(82)), [1, 2]);
}

#[test]
fn a_frame_that_restarts_is_shown_without_waiting_for_older_ones() {
    let mut a = Assembler::new(timing());
    feed(&mut a, 0, &cut(0, KEY, 0, 1));
    assert_eq!(shown(&a.poll(0)), [0]);
    feed(&mut a, 33, &cut(1, DELTA, 0, 2)[..1]);
    feed(&mut a, 66, &cut(2, KEY, 2, 2));
    assert_eq!(shown(&a.poll(66)), [2]);
    assert_eq!(a.take_counts(), (1, 0));
    // What is left of frame 1 arrives late and changes nothing.
    feed(&mut a, 70, &cut(1, DELTA, 0, 2)[1..]);
    feed(&mut a, 99, &cut(3, DELTA, 2, 1));
    assert_eq!(shown(&a.poll(99)), [3]);
}

#[test]
fn a_large_frame_that_keeps_arriving_is_not_given_up() {
    let mut a = Assembler::new(timing());
    let frame = cut(0, KEY, 0, 60);
    let mut events = Vec::new();
    for (index, datagram) in frame.iter().enumerate() {
        let now = index as u64 * 5;
        feed(&mut a, now, std::slice::from_ref(datagram));
        events.extend(a.poll(now));
    }
    assert_eq!(shown(&events), [0]);
    assert!(asked(&events).is_empty(), "{:?}", asked(&events));
}

#[test]
fn a_far_path_is_not_asked_twice_within_one_round_trip() {
    let mut a = Assembler::new(timing());
    a.set_round_trip(80);
    let frame = cut(0, KEY, 0, 3);
    feed(&mut a, 0, &[frame[0].clone(), frame[2].clone()]);
    assert_eq!(a.poll(0), [Event::Resend { frame: 0, fragments: vec![1] }]);
    assert!(a.poll(99).is_empty());
    assert_eq!(a.poll(100), [Event::Resend { frame: 0, fragments: vec![1] }]);
}

#[test]
fn duplicates_and_fragments_of_finished_frames_are_ignored() {
    let mut a = Assembler::new(timing());
    let frame = cut(0, KEY, 0, 2);
    feed(&mut a, 0, &[frame[0].clone(), frame[0].clone(), frame[1].clone()]);
    assert_eq!(shown(&a.poll(0)), [0]);
    feed(&mut a, 1, &frame);
    assert!(a.poll(1).is_empty());
    assert!(a.poll(400).is_empty());
}

#[test]
fn after_a_pause_only_frames_from_after_it_count() {
    let mut a = Assembler::new(timing()).starting_at(9);
    // A whole key frame and part of another, sent before the pause.
    feed(&mut a, 0, &cut(7, KEY, 7, 2));
    feed(&mut a, 0, &cut(8, DELTA, 7, 3)[..1]);
    assert!(a.poll(0).is_empty());
    feed(&mut a, 20, &cut(9, KEY, 9, 2));
    feed(&mut a, 21, &cut(10, DELTA, 9, 1));
    let events = a.poll(21);
    assert_eq!(shown(&events), [9, 10]);
    assert!(asked(&events).is_empty());
    assert_eq!(a.take_counts(), (0, 0), "the earlier ones are not lost");
}
