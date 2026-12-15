//! Video of two views over real QUIC: a lane each on the host's side, and
//! `macremote_proto::video::ViewFrames` to take it in on the viewer's.

use super::frame_tests::WAIT;
use super::tests::pair;
use super::*;
use crate::frames::{FrameEvent, FrameLane, FrameReceiver, Sent};
use macremote_proto::video::{FrameInfo, FrameKind, StreamHeader, Timing, ViewFrames, ViewStep};
use macremote_proto::ViewKey;
use std::collections::BTreeMap;
use std::time::Instant;

/// `done` can come true without an event.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

const DESKTOP: ViewKey = ViewKey { view: 0, generation: 1 };
const WINDOW: ViewKey = ViewKey { view: 1, generation: 1 };

/// Sends a frame as the host does; only number 0 is a key frame.
fn send(lane: &FrameLane, view: ViewKey, number: u32, len: usize) -> Sent {
    let kind = if number == 0 { FrameKind::Key } else { FrameKind::Delta };
    let info = FrameInfo { number, chain: 0, capture_us: 0, kind, confirm: false };
    let body = vec![view.view as u8 + number as u8; len];
    let header = StreamHeader { info, body_len: len as u32 }.encode();
    lane.send(number.into(), &[&view.prefix(), &header, &body]).unwrap()
}

struct Viewer {
    receiver: FrameReceiver,
    frames: ViewFrames,
    shown: BTreeMap<ViewKey, Vec<u32>>,
}

impl Viewer {
    /// Takes frames in until `done` says so. Time stands still, so that nothing
    /// is late on a busy machine.
    fn take(&mut self, done: impl Fn(&Viewer) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < WAIT, "not in time");
            match self.receiver.next(LOOK_AGAIN).unwrap() {
                Some(FrameEvent::Opened { stream }) => self.frames.on_stream(stream),
                Some(FrameEvent::Data { stream, bytes }) => self.frames.on_data(0, stream, &bytes),
                Some(FrameEvent::End { stream }) => self.frames.on_end(stream),
                Some(FrameEvent::Reset { stream }) => self.frames.on_reset(stream),
                None => {}
            }
            self.step();
        }
    }

    fn step(&mut self) {
        for step in self.frames.poll(0) {
            match step {
                ViewStep::Frame(key, frame) => {
                    let expected = key.view as u8 + frame.info.number as u8;
                    assert!(frame.body.iter().all(|byte| *byte == expected), "bytes of another frame");
                    self.shown.entry(key).or_default().push(frame.info.number);
                }
                ViewStep::Stop { stream } => self.receiver.stop(stream),
                ViewStep::Recover { key, .. } => panic!("no time passes, but {key} asks"),
            }
        }
    }

    fn shown(&self, key: ViewKey) -> usize {
        self.shown.get(&key).map_or(0, Vec::len)
    }
}

#[test]
fn a_view_stops_and_starts_again_while_the_other_shows_every_frame() {
    const FRAMES: u32 = 60;
    let (host, viewer) = pair();
    let mut viewer = Viewer {
        receiver: viewer.frames.receive(),
        frames: ViewFrames::new(Timing::default()),
        shown: BTreeMap::new(),
    };
    viewer.frames.start(DESKTOP);
    viewer.frames.start(WINDOW);

    let (desktop, window) = (host.frames.lane(), host.frames.lane());
    let sending_window = {
        let window = window.clone();
        std::thread::spawn(move || {
            for number in 0..FRAMES {
                assert_eq!(send(&window, WINDOW, number, 50_000), Sent::Whole);
            }
        })
    };
    let sending_desktop = {
        let desktop = desktop.clone();
        std::thread::spawn(move || {
            assert_eq!(send(&desktop, DESKTOP, 0, 50_000), Sent::Whole);
            // Would take five seconds by itself; the viewer stops it.
            send(&desktop, DESKTOP, 1, 40_000_000)
        })
    };
    viewer.take(|viewer| viewer.shown(DESKTOP) == 1 && viewer.shown(WINDOW) >= 5);

    // The viewer turns the desktop off: its stream ends from this side, before
    // the host has heard of it.
    viewer.frames.stop(DESKTOP);
    viewer.step();
    viewer.take(|_| sending_desktop.is_finished());
    assert_eq!(sending_desktop.join().unwrap(), Sent::Abandoned);
    desktop.close();

    // And on again, with a new lane whose frames count from 0.
    let again = ViewKey { generation: 2, ..DESKTOP };
    viewer.frames.start(again);
    let lane = host.frames.lane();
    let sending_again = std::thread::spawn(move || {
        for number in 0..10 {
            assert_eq!(send(&lane, again, number, 50_000), Sent::Whole);
        }
    });
    viewer.take(|viewer| viewer.shown(again) == 10 && viewer.shown(WINDOW) == FRAMES as usize);
    sending_window.join().unwrap();
    sending_again.join().unwrap();
    assert_eq!(viewer.shown[&WINDOW], (0..FRAMES).collect::<Vec<_>>());
    assert_eq!(viewer.shown[&again], (0..10).collect::<Vec<_>>());
    assert_eq!(viewer.shown[&DESKTOP], [0], "nothing of the stopped generation");
}
