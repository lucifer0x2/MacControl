//! Two views on one connection, with their streams mixed, lost and abandoned.

use super::*;
use crate::video::{FrameInfo, FrameKind, StreamHeader};

pub(super) const DESKTOP: ViewKey = ViewKey { view: 0, generation: 5 };
pub(super) const WINDOW: ViewKey = ViewKey { view: 1, generation: 1 };
const KEY: FrameKind = FrameKind::Key;
const DELTA: FrameKind = FrameKind::Delta;

fn timing() -> Timing {
    Timing { recover_repeat_ms: 200, behind_ms: 150, ..Timing::default() }
}

/// Both views running.
fn both() -> ViewFrames {
    let mut frames = ViewFrames::new(timing());
    frames.start(DESKTOP);
    frames.start(WINDOW);
    frames
}

/// What the host writes on the stream of a frame captured 33 ms after the one
/// before it. The body tells the views apart.
pub(super) fn wire(view: ViewKey, number: u32, kind: FrameKind, chain: u32) -> Vec<u8> {
    let info = FrameInfo { number, chain, capture_us: number as u64 * 33_000, kind, confirm: false };
    let body = [view.view as u8; 300];
    [&view.prefix()[..], &StreamHeader { info, body_len: 300 }.encode(), &body].concat()
}

/// A frame's stream arrives whole.
fn whole(frames: &mut ViewFrames, now_ms: u64, stream: u64, bytes: &[u8]) {
    frames.on_stream(stream);
    frames.on_data(now_ms, stream, bytes);
    frames.on_end(stream);
}

/// View and number of the frames that came out; each has to hold its view's bytes.
fn shown(steps: &[ViewStep]) -> Vec<(u16, u32)> {
    let frame = |step: &ViewStep| match step {
        ViewStep::Frame(key, frame) => {
            assert!(frame.body == [key.view as u8; 300], "another view's bytes");
            Some((key.view, frame.info.number))
        }
        _ => None,
    };
    steps.iter().filter_map(frame).collect()
}

/// Everything but the frames.
fn rest(steps: &[ViewStep]) -> Vec<ViewStep> {
    steps.iter().filter(|step| !matches!(step, ViewStep::Frame(..))).cloned().collect()
}

/// Both views have shown their frames 0 and 1.
fn running() -> ViewFrames {
    let mut frames = both();
    whole(&mut frames, 0, 0, &wire(DESKTOP, 0, KEY, 0));
    whole(&mut frames, 0, 1, &wire(WINDOW, 0, KEY, 0));
    whole(&mut frames, 33, 2, &wire(WINDOW, 1, DELTA, 0));
    whole(&mut frames, 33, 3, &wire(DESKTOP, 1, DELTA, 0));
    let steps = frames.poll(33);
    assert_eq!(shown(&steps), [(0, 0), (0, 1), (1, 0), (1, 1)]);
    assert!(rest(&steps).is_empty(), "gaps in the stream indexes of a view mean nothing");
    frames
}

#[test]
fn mixed_streams_come_out_as_each_views_frames_in_order() {
    let mut frames = running();
    assert!(!frames.waiting());
    // A piece of one, a piece of the other, cut inside the prefix and the header.
    let (desktop, window) = (wire(DESKTOP, 2, DELTA, 0), wire(WINDOW, 2, DELTA, 0));
    frames.on_stream(4);
    frames.on_stream(5);
    frames.on_data(66, 4, &desktop[..3]);
    frames.on_data(66, 5, &window[..20]);
    frames.on_data(67, 4, &desktop[3..]);
    frames.on_end(4);
    assert_eq!(shown(&frames.poll(67)), [(0, 2)]);
    frames.on_data(68, 5, &window[20..]);
    frames.on_end(5);
    assert_eq!(shown(&frames.poll(68)), [(1, 2)]);
}

#[test]
fn a_view_that_is_broken_leaves_the_other_alone() {
    let mut frames = running();
    frames.on_stream(4);
    frames.on_data(66, 4, &wire(DESKTOP, 2, DELTA, 0)[..100]);
    frames.on_reset(4);
    let mut steps = Vec::new();
    for number in 2..12u32 {
        let now_ms = number as u64 * 33;
        whole(&mut frames, now_ms, number as u64 + 3, &wire(WINDOW, number, DELTA, 0));
        steps.extend(frames.poll(now_ms));
    }
    assert_eq!(shown(&steps), (2..12).map(|number| (1, number)).collect::<Vec<_>>());
    assert_eq!(rest(&steps), [ViewStep::Recover { key: DESKTOP, from: 3 }]);
    // The answer mends it; what was lost is counted for that view alone.
    whole(&mut frames, 400, 40, &wire(DESKTOP, 6, FrameKind::Recovery, 6));
    assert_eq!(shown(&frames.poll(400)), [(0, 6)]);
    assert_eq!((frames.take_lost(DESKTOP), frames.take_lost(WINDOW)), (4, 0));
}

#[test]
fn a_stream_that_may_be_anyones_holds_back_only_a_frame_with_a_gap_before_it() {
    let mut frames = running();
    // Nothing of stream 4 has arrived. It is frame 2 of the window.
    frames.on_stream(4);
    whole(&mut frames, 66, 5, &wire(DESKTOP, 2, DELTA, 0));
    whole(&mut frames, 99, 6, &wire(WINDOW, 3, DELTA, 0));
    let steps = frames.poll(99);
    assert_eq!(shown(&steps), [(0, 2)], "its own frame before that is here");
    assert!(rest(&steps).is_empty(), "the window's gap may still be filled");
    frames.on_data(110, 4, &wire(WINDOW, 2, DELTA, 0));
    frames.on_end(4);
    let steps = frames.poll(110);
    assert_eq!((shown(&steps), rest(&steps)), (vec![(1, 2), (1, 3)], vec![]));
}

#[test]
fn a_gap_is_a_gap_once_the_stream_turns_out_to_be_anothers() {
    let mut frames = running();
    frames.on_stream(4);
    whole(&mut frames, 250, 5, &wire(WINDOW, 8, DELTA, 0));
    assert!(frames.poll(250).iter().all(|step| !matches!(step, ViewStep::Stop { .. })));
    whole(&mut frames, 251, 4, &wire(DESKTOP, 2, DELTA, 0));
    frames.poll(251);
    // The window's frame 8 was let go, so its successor has nothing to follow.
    frames.on_stream(6);
    frames.on_data(252, 6, &wire(WINDOW, 9, DELTA, 0)[..50]);
    assert_eq!(rest(&frames.poll(252)), [ViewStep::Stop { stream: 6 }]);
}

#[test]
fn a_stream_abandoned_before_its_prefix_is_a_gap_for_its_own_view_only() {
    let mut frames = running();
    frames.on_stream(4); // frame 2 of the window
    frames.on_stream(5); // frame 2 of the desktop
    frames.on_data(100, 4, &WINDOW.prefix()[..4]);
    whole(&mut frames, 100, 6, &wire(DESKTOP, 3, DELTA, 0));
    whole(&mut frames, 100, 7, &wire(WINDOW, 3, DELTA, 0));
    assert!(frames.poll(100).is_empty());
    frames.on_reset(4);
    assert!(frames.poll(101).is_empty(), "the other one may still be the window's");
    frames.on_data(102, 5, &wire(DESKTOP, 2, DELTA, 0));
    frames.on_end(5);
    let steps = frames.poll(102);
    assert_eq!((shown(&steps), rest(&steps)), (vec![(0, 2), (0, 3)], vec![]));
    assert_eq!(frames.poll(220), [ViewStep::Recover { key: WINDOW, from: 4 }]);
}

#[test]
fn a_first_key_frame_not_known_yet_keeps_the_frames_built_on_it() {
    let mut frames = both();
    frames.on_stream(0); // the window's key frame
    whole(&mut frames, 10, 1, &wire(WINDOW, 1, DELTA, 0));
    whole(&mut frames, 20, 2, &wire(WINDOW, 2, DELTA, 0));
    assert!(frames.poll(20).is_empty());
    whole(&mut frames, 30, 0, &wire(WINDOW, 0, KEY, 0));
    assert_eq!(shown(&frames.poll(30)), [(1, 0), (1, 1), (1, 2)]);
}

#[test]
fn a_stream_that_waits_for_its_turn_makes_nobody_ask_for_anything() {
    let mut frames = running();
    frames.on_stream(4); // of a view that is served later
    for now_ms in (40..2_000).step_by(50) {
        assert!(frames.poll(now_ms).is_empty());
    }
    assert!(!frames.waiting(), "and needs no polling");
}

#[test]
fn a_stopped_view_gives_up_its_streams_and_nothing_of_it_comes_out() {
    let mut frames = running();
    frames.on_stream(4);
    frames.on_data(66, 4, &wire(DESKTOP, 2, DELTA, 0)[..100]);
    frames.on_stream(5); // also the desktop's, but nobody knows yet
    whole(&mut frames, 70, 6, &wire(WINDOW, 2, DELTA, 0));
    frames.stop(DESKTOP);
    let steps = frames.poll(70);
    assert_eq!((shown(&steps), rest(&steps)), (vec![(1, 2)], vec![ViewStep::Stop { stream: 4 }]));
    // What was on its way: the rest of one, the start of the other, a whole new one.
    frames.on_data(71, 4, &wire(DESKTOP, 2, DELTA, 0)[100..]);
    frames.on_end(4);
    frames.on_data(71, 5, &wire(DESKTOP, 3, DELTA, 0)[..30]);
    whole(&mut frames, 72, 7, &wire(DESKTOP, 4, KEY, 4));
    assert_eq!(frames.poll(72), [ViewStep::Stop { stream: 5 }, ViewStep::Stop { stream: 7 }]);
    assert!(!frames.waiting());
}

#[test]
fn a_new_generation_starts_from_its_own_frame_0_and_the_old_one_stays_out() {
    let mut frames = running();
    frames.on_stream(4);
    frames.on_data(66, 4, &wire(DESKTOP, 2, DELTA, 0)[..100]);
    let next = ViewKey { generation: 6, ..DESKTOP };
    frames.start(next);
    frames.start(DESKTOP); // comes too late to mean anything
    whole(&mut frames, 80, 5, &wire(DESKTOP, 3, KEY, 3));
    whole(&mut frames, 80, 6, &wire(next, 0, KEY, 0));
    whole(&mut frames, 81, 7, &wire(ViewKey { generation: 7, ..DESKTOP }, 0, KEY, 0));
    let steps = frames.poll(81);
    assert_eq!(shown(&steps), [(0, 0)]);
    assert!(matches!(&steps[0], ViewStep::Frame(key, _) if *key == next));
    let stops = [4, 5, 7].map(|stream| ViewStep::Stop { stream });
    assert_eq!(rest(&steps), stops, "older ones, and one that was never asked for");

    frames.stop(DESKTOP); // an old generation
    whole(&mut frames, 90, 8, &wire(next, 1, DELTA, 0));
    assert_eq!(shown(&frames.poll(90)), [(0, 1)]);
    // Starting it twice does not start it over.
    frames.start(next);
    whole(&mut frames, 100, 9, &wire(next, 2, DELTA, 0));
    assert_eq!(shown(&frames.poll(100)), [(0, 2)]);
}

#[test]
fn a_stream_that_is_no_frame_breaks_only_the_view_it_names() {
    let mut frames = running();
    let mut junk = DESKTOP.prefix().to_vec();
    junk.extend([0xff; 60]);
    whole(&mut frames, 66, 4, &junk);
    whole(&mut frames, 66, 5, &wire(WINDOW, 2, DELTA, 0));
    whole(&mut frames, 66, 6, &[1, 2, 3]); // not even a prefix
    let steps = frames.poll(400);
    assert_eq!(shown(&steps), [(1, 2)]);
    assert!(steps.contains(&ViewStep::Recover { key: DESKTOP, from: 2 }), "{steps:?}");
}
