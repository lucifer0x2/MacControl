//! Frames of two pictures on one connection, each with a lane of its own.

use super::frame_tests::{frame, Seen, WAIT};
use super::tests::pair;
use super::*;
use crate::frames::{FrameEvent, FrameLane, Sent};
use std::thread::JoinHandle;

fn sending(lane: &FrameLane, order: u64, body: Vec<u8>) -> JoinHandle<Sent> {
    let lane = lane.clone();
    std::thread::spawn(move || lane.send(order, &[&body]).unwrap())
}

#[test]
fn a_frame_abandoned_in_the_middle_takes_nothing_of_the_other_lane_with_it() {
    const FRAMES: u64 = 30;
    let (host, viewer) = pair();
    let receiver = viewer.frames.receive();
    let (desktop, window) = (host.frames.lane(), host.frames.lane());
    // At the pacing rate this one would take five seconds. It is stream 0.
    let long = sending(&desktop, 0, frame(0, 40_000_000));
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.data.contains_key(&0));
    let frames = {
        let window = window.clone();
        std::thread::spawn(move || {
            for order in 0..FRAMES {
                assert_eq!(window.send(order, &[&frame(order + 1, 60_000)]).unwrap(), Sent::Whole);
            }
        })
    };
    // Both are under way when the long one is given up.
    seen.take(&receiver, |seen| seen.ended.len() == 5);
    assert!(!long.is_finished());
    desktop.abandon_below(FRAMES); // numbers the other lane uses as well
    assert_eq!(long.join().unwrap(), Sent::Abandoned);
    frames.join().unwrap();
    seen.take(&receiver, |seen| seen.ended.len() as u64 == FRAMES && seen.reset == [0]);
    for stream in 1..=FRAMES {
        assert!(seen.data[&stream] == frame(stream, 60_000), "stream {stream}");
    }
    // The lane goes on with the next number that was not given up.
    assert_eq!(desktop.send(FRAMES - 1, &[b"late"]).unwrap(), Sent::Abandoned);
    assert_eq!(desktop.send(FRAMES, &[b"next"]).unwrap(), Sent::Whole);
    seen.take(&receiver, |seen| seen.ended.contains(&(FRAMES + 1)));
    assert_eq!(seen.data[&(FRAMES + 1)], b"next");
}

#[test]
fn a_closed_lane_sends_nothing_more_and_a_new_one_starts_over() {
    let (host, viewer) = pair();
    // Nobody reads yet, so these two stand still after 1.25 MB each.
    let (old, other) = (host.frames.lane(), host.frames.lane());
    let (stopped, kept) = (sending(&old, 70, frame(0, 2_000_000)), sending(&other, 0, frame(1, 2_000_000)));
    old.close();
    assert_eq!(stopped.join().unwrap(), Sent::Abandoned);
    assert_eq!(old.send(u64::MAX - 1, &[b"late"]).unwrap(), Sent::Abandoned);
    assert_eq!(host.frames.lane().send(0, &[b"first"]).unwrap(), Sent::Whole);

    let receiver = viewer.frames.receive();
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.ended.len() == 2);
    assert_eq!(kept.join().unwrap(), Sent::Whole);
    assert!(seen.data.values().any(|data| *data == frame(1, 2_000_000)));
    assert!(seen.data.values().any(|data| data == b"first"));
    assert!(seen.data.values().all(|data| data != b"late"));
}

/// How much arrives of the stream of `other` from the first byte to the end
/// of a frame that another lane sends meanwhile. Both streams are the first
/// of their lane, `other` is stream 0.
fn beside(background: &FrameLane, front: &FrameLane, viewer: &Connection) -> usize {
    let receiver = viewer.frames.receive();
    let long = sending(background, 0, vec![0; 40_000_000]);
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.data.contains_key(&0));
    let short = sending(front, 0, vec![1; 2_000_000]);
    let (mut meanwhile, mut begun) = (0, false);
    loop {
        match receiver.next(WAIT).unwrap().expect("an event in time") {
            FrameEvent::Data { stream: 0, bytes } if begun => meanwhile += bytes.len(),
            FrameEvent::Data { stream: 1, .. } => begun = true,
            FrameEvent::End { stream: 1 } => break,
            _ => {}
        }
    }
    assert_eq!(short.join().unwrap(), Sent::Whole);
    background.close();
    assert_eq!(long.join().unwrap(), Sent::Abandoned);
    meanwhile
}

#[test]
fn a_focused_lane_goes_first() {
    let (host, viewer) = pair();
    let (background, front) = (host.frames.lane(), host.frames.lane());
    front.set_focused(true);
    let meanwhile = beside(&background, &front, &viewer);
    println!("{meanwhile} bytes of the other lane while 2000000 went out with the focus");
    assert!(meanwhile < 2 * Tuning::default().send_window_bytes as usize, "{meanwhile} bytes of the other lane");
}

#[test]
fn lanes_of_the_same_rank_both_get_on() {
    let (host, viewer) = pair();
    let meanwhile = beside(&host.frames.lane(), &host.frames.lane(), &viewer);
    println!("{meanwhile} bytes of the other lane while 2000000 went out without the focus");
    assert!(meanwhile > 2 * Tuning::default().send_window_bytes as usize, "{meanwhile} bytes of the other lane");
}

#[test]
fn the_focus_can_move_while_frames_are_on_their_way() {
    let (host, viewer) = pair();
    let receiver = viewer.frames.receive();
    let (first, second) = (host.frames.lane(), host.frames.lane());
    first.set_focused(true);
    let long = sending(&first, 0, frame(0, 40_000_000));
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.data.contains_key(&0));
    let waiting = sending(&second, 0, frame(1, 2_000_000));
    seen.take(&receiver, |seen| seen.data[&0].len() > 2_000_000);
    assert!(!waiting.is_finished(), "it has to wait for the other one");
    first.set_focused(false);
    second.set_focused(true);
    seen.take(&receiver, |seen| seen.ended == [1]);
    assert_eq!(waiting.join().unwrap(), Sent::Whole);
    assert!(!long.is_finished());
    assert!(seen.data[&0].len() < 20_000_000);
    first.close();
    assert_eq!(long.join().unwrap(), Sent::Abandoned);
}
