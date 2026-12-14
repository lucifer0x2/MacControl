//! Ordering and broken chains.

use super::*;
use crate::video::header::StreamHeader;

pub(super) const KEY: FrameKind = FrameKind::Key;
pub(super) const DELTA: FrameKind = FrameKind::Delta;
pub(super) const RECOVERY: FrameKind = FrameKind::Recovery;

/// Fixed waits, so the tests do not move with the defaults.
pub(super) fn timing() -> Timing {
    Timing { recover_repeat_ms: 200, behind_ms: 150, ..Timing::default() }
}

/// What the host writes on the stream of a frame captured 33 ms after the
/// one before it.
pub(super) fn wire(number: u32, kind: FrameKind, chain: u32) -> Vec<u8> {
    let info = FrameInfo { number, chain, capture_us: number as u64 * 33_000, kind, confirm: false };
    let body = vec![number as u8; 300];
    let mut out = StreamHeader { info, body_len: body.len() as u32 }.encode().to_vec();
    out.extend(body);
    out
}

/// A frame's stream arrives whole.
pub(super) fn whole(s: &mut Sequencer, now_ms: u64, stream: u64, bytes: &[u8]) {
    s.on_stream(now_ms, stream);
    s.on_data(now_ms, stream, bytes);
    s.on_end(stream);
}

pub(super) fn shown(steps: &[Step]) -> Vec<u32> {
    steps.iter().filter_map(|step| if let Step::Frame(f) = step { Some(f.info.number) } else { None }).collect()
}

pub(super) fn stopped(steps: &[Step]) -> Vec<u64> {
    steps.iter().filter_map(|step| if let Step::Stop { stream } = step { Some(*stream) } else { None }).collect()
}

pub(super) fn asked(steps: &[Step]) -> Vec<u32> {
    steps.iter().filter_map(|step| if let Step::Recover { from } = step { Some(*from) } else { None }).collect()
}

#[test]
fn whole_frames_come_out_in_order_and_nothing_is_asked() {
    let mut s = Sequencer::new(timing());
    assert!(!s.waiting(), "the host may send its video another way");
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    whole(&mut s, 34, 1, &wire(1, DELTA, 0));
    whole(&mut s, 67, 2, &wire(2, DELTA, 0));
    let steps = s.poll(67);
    assert_eq!(shown(&steps), [0, 1, 2]);
    assert_eq!(steps.len(), 3);
    let Step::Frame(first) = &steps[0] else { panic!() };
    assert_eq!(first.body, vec![0u8; 300]);
    assert_eq!(s.take_lost(), 0);
    assert!(!s.waiting());
    assert!(s.poll(5_000).is_empty(), "a quiet, intact stream needs nothing");
}

#[test]
fn a_frame_waits_for_the_one_before_it_and_for_its_own_end() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    assert_eq!(shown(&s.poll(0)), [0]);
    // Frame 1 arrives in pieces, frame 2 whole in between.
    let first = wire(1, DELTA, 0);
    s.on_stream(33, 1);
    s.on_data(33, 1, &first[..10]);
    whole(&mut s, 40, 2, &wire(2, DELTA, 0));
    assert!(s.poll(40).is_empty());
    s.on_data(50, 1, &first[10..]);
    assert!(s.poll(50).is_empty(), "all bytes are there, but the stream has not ended");
    s.on_end(1);
    assert_eq!(shown(&s.poll(51)), [1, 2]);
}

#[test]
fn a_whole_key_or_recovery_frame_is_shown_past_what_is_missing_before_it() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    s.poll(0);
    s.on_stream(33, 1);
    s.on_data(33, 1, &wire(1, DELTA, 0)[..50]);
    s.on_stream(40, 2); // nothing of frame 2 has arrived
    whole(&mut s, 70, 3, &wire(3, RECOVERY, 3));
    whole(&mut s, 71, 4, &wire(4, DELTA, 3));
    let steps = s.poll(71);
    assert_eq!(shown(&steps), [3, 4]);
    assert_eq!(stopped(&steps), [1, 2], "the rest of the older streams is not wanted");
    assert!(asked(&steps).is_empty());
    assert_eq!(s.take_lost(), 2);
    // What still arrives of the older streams is ignored.
    s.on_data(80, 1, &wire(1, DELTA, 0)[50..]);
    s.on_end(1);
    assert!(s.poll(80).is_empty());
}

#[test]
fn frames_in_order_go_before_a_key_frame_that_is_whole_as_well() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    assert_eq!(shown(&s.poll(0)), [0]);
    whole(&mut s, 33, 1, &wire(1, DELTA, 0));
    whole(&mut s, 66, 2, &wire(2, KEY, 2));
    let steps = s.poll(66);
    assert_eq!(shown(&steps), [1, 2]);
    assert!(stopped(&steps).is_empty());
    assert_eq!(s.take_lost(), 0);
}

#[test]
fn an_abandoned_frame_breaks_the_chain_and_a_recovery_frame_mends_it() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    s.poll(0);
    s.on_stream(300, 1);
    s.on_data(300, 1, &wire(1, DELTA, 0)[..100]);
    whole(&mut s, 300, 2, &wire(2, DELTA, 0));
    s.on_stream(300, 3);
    s.on_reset(1);
    let steps = s.poll(300);
    assert!(shown(&steps).is_empty());
    assert_eq!(asked(&steps), [3]);
    assert!(stopped(&steps).is_empty(), "frame 2's stream had ended, and stream 3 may be the recovery frame");

    // More of the dead chain is stopped as soon as its header says what it is.
    s.on_data(310, 3, &wire(3, DELTA, 0)[..30]);
    assert_eq!(s.poll(310), [Step::Stop { stream: 3 }]);
    whole(&mut s, 350, 4, &wire(4, RECOVERY, 4));
    whole(&mut s, 351, 5, &wire(5, DELTA, 4));
    assert_eq!(shown(&s.poll(351)), [4, 5]);
    assert_eq!(s.take_lost(), 3);
}

#[test]
fn a_recovery_frame_whose_header_is_late_keeps_the_frames_built_on_it() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    s.poll(0);
    s.on_stream(300, 1);
    s.on_stream(300, 2); // the recovery frame, its first packet lost
    whole(&mut s, 300, 3, &wire(3, DELTA, 2));
    s.on_reset(1);
    let steps = s.poll(300);
    assert_eq!(asked(&steps), [4], "it cannot know yet that a recovery frame is coming");
    assert!(stopped(&steps).is_empty());
    s.on_data(330, 2, &wire(2, RECOVERY, 2));
    s.on_end(2);
    assert_eq!(shown(&s.poll(330)), [2, 3]);
}

#[test]
fn a_recovery_is_asked_for_again_only_after_a_while() {
    let mut s = Sequencer::new(timing());
    s.on_stream(100, 0); // the first frame, nothing of it arrived yet
    assert!(s.poll(100).is_empty(), "the first frame is on its way");
    assert_eq!(asked(&s.poll(300)), [0], "but not for this long");
    assert!(s.poll(499).is_empty());
    assert_eq!(asked(&s.poll(500)), [0]);
    s.on_data(510, 0, &wire(0, KEY, 0));
    s.on_end(0);
    assert_eq!(shown(&s.poll(510)), [0]);
    assert!(s.poll(2_000).is_empty());
}

#[test]
fn nothing_is_asked_before_the_first_stream() {
    // The host may send its video as datagrams or on the one stream, and
    // would take a request from here as one about that video.
    let mut s = Sequencer::new(timing());
    for now_ms in (0..5_000).step_by(5) {
        assert!(s.poll(now_ms).is_empty(), "asked at {now_ms} ms");
    }
}

#[test]
fn a_gap_in_the_numbers_is_a_broken_chain() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    s.poll(0);
    // The host never sent frame 1.
    whole(&mut s, 300, 1, &wire(2, DELTA, 0));
    let steps = s.poll(300);
    assert!(shown(&steps).is_empty());
    assert_eq!(asked(&steps), [3]);
}

#[test]
fn a_stream_that_does_not_read_as_a_frame_counts_as_abandoned() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    s.poll(0);
    // Shorter than its header says.
    let short = wire(1, DELTA, 0);
    whole(&mut s, 300, 1, &short[..short.len() - 1]);
    assert_eq!(asked(&s.poll(300)), [2]);
    // A delta frame that names itself as its chain start.
    whole(&mut s, 510, 2, &wire(2, DELTA, 2));
    whole(&mut s, 520, 3, &wire(3, KEY, 3));
    assert_eq!(shown(&s.poll(520)), [3]);
}

#[test]
fn too_much_pending_is_let_go() {
    let mut s = Sequencer::new(timing());
    whole(&mut s, 0, 0, &wire(0, KEY, 0));
    s.poll(0);
    for stream in 1..=(MAX_PENDING as u64 + 1) {
        s.on_stream(1, stream);
    }
    let steps = s.poll(1);
    assert_eq!(stopped(&steps).len(), MAX_PENDING + 1);
    assert!(asked(&s.poll(300)).len() == 1);
}

#[test]
fn after_a_pause_only_frames_from_after_it_count() {
    let mut s = Sequencer::new(timing()).starting_at(9);
    // Sent before the pause: a whole key frame, and one that builds on it.
    whole(&mut s, 0, 7, &wire(7, KEY, 7));
    whole(&mut s, 0, 8, &wire(8, DELTA, 7));
    let steps = s.poll(0);
    assert_eq!(shown(&steps), []);
    assert_eq!(stopped(&steps), [7, 8]);
    whole(&mut s, 20, 9, &wire(9, KEY, 9));
    whole(&mut s, 53, 10, &wire(10, DELTA, 9));
    let steps = s.poll(53);
    assert_eq!(shown(&steps), [9, 10]);
    assert_eq!(asked(&steps), []);
    assert_eq!(s.take_lost(), 0, "the earlier ones are not lost");
}
