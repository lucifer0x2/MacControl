//! A stream per frame between host and viewer on two loopback sockets.

use super::tests::{host, socket, TOKEN};
use super::*;
use crate::frames::{FrameEvent, FrameReceiver, Sent};
use std::collections::BTreeMap;

const WAIT: Duration = Duration::from_secs(10);

fn pair() -> (Connection, Connection) {
    let (address, fingerprint, hosting) = host(TOKEN);
    let viewer = dial(socket(), address, fingerprint, TOKEN, Tuning::default()).unwrap();
    (hosting.join().unwrap().unwrap(), viewer)
}

fn frame(index: u64, len: usize) -> Vec<u8> {
    (0..len).map(|i| (i as u64 + index) as u8).collect()
}

/// What became of each stream, taken from the events until `done` says so.
#[derive(Default)]
struct Seen {
    opened: Vec<u64>,
    data: BTreeMap<u64, Vec<u8>>,
    ended: Vec<u64>,
    reset: Vec<u64>,
}

impl Seen {
    fn take(&mut self, receiver: &FrameReceiver, done: impl Fn(&Seen) -> bool) {
        while !done(self) {
            match receiver.next(WAIT).unwrap().expect("an event in time") {
                FrameEvent::Opened { stream } => {
                    assert!(!self.data.contains_key(&stream), "a stream is reported before its data");
                    self.opened.push(stream);
                }
                FrameEvent::Data { stream, bytes } => self.data.entry(stream).or_default().extend(bytes),
                FrameEvent::End { stream } => self.ended.push(stream),
                FrameEvent::Reset { stream } => self.reset.push(stream),
            }
        }
    }
}

#[test]
fn every_frame_arrives_whole_on_a_stream_of_its_own() {
    let (host, viewer) = pair();
    let receiver = viewer.frames.receive();
    // The fourth is larger than the send window, so sending has to wait for the viewer.
    let sizes = [0usize, 1, 90_000, 700_000, 30_000];
    let sending = {
        let frames = host.frames.clone();
        std::thread::spawn(move || {
            for (index, len) in sizes.iter().enumerate() {
                let body = frame(index as u64, *len);
                assert_eq!(frames.send(index as u64, &[&body[..len / 3], &body[len / 3..]]).unwrap(), Sent::Whole);
            }
        })
    };
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.ended.len() == sizes.len());
    sending.join().unwrap();
    assert_eq!(seen.opened, [0, 1, 2, 3, 4]);
    assert!(seen.reset.is_empty());
    for (index, len) in sizes.iter().enumerate() {
        let got = seen.data.get(&(index as u64)).cloned().unwrap_or_default();
        assert!(got == frame(index as u64, *len), "frame {index}");
    }

    host.handle.close();
    assert!(receiver.next(WAIT).is_err(), "a closed connection ends the events");
    assert!(host.frames.send(9, &[b"late"]).is_err());
}

#[test]
fn an_abandoned_frame_stops_being_sent_and_frees_the_sender() {
    let (host, viewer) = pair();
    // Nobody reads on the viewer's side yet, so a stream takes 1.25 MB and
    // the send of a larger frame stands still.
    let blocked = {
        let frames = host.frames.clone();
        std::thread::spawn(move || frames.send(0, &[&frame(0, 3_000_000)]).unwrap())
    };
    std::thread::sleep(Duration::from_millis(500));
    assert!(!blocked.is_finished());
    host.frames.abandon_below(1);
    assert_eq!(blocked.join().unwrap(), Sent::Abandoned);
    // Abandoned before it is sent: nothing of it leaves. The next one does.
    assert_eq!(host.frames.send(0, &[b"too late"]).unwrap(), Sent::Abandoned);
    assert_eq!(host.frames.send(1, &[b"next"]).unwrap(), Sent::Whole);

    let receiver = viewer.frames.receive();
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.reset.len() + seen.ended.len() == 2);
    assert_eq!((seen.reset, seen.ended), (vec![0], vec![1]));
    assert_eq!(seen.opened, [0, 1]);
    assert_eq!(seen.data.get(&1).map(Vec::as_slice), Some(&b"next"[..]));
    assert!(seen.data.get(&0).is_none_or(|part| part.len() < 3_000_000));
}

#[test]
fn a_frame_the_viewer_stops_frees_the_sender_too() {
    let (host, viewer) = pair();
    let receiver = viewer.frames.receive();
    // At the pacing rate this frame would take five seconds.
    let long = {
        let frames = host.frames.clone();
        std::thread::spawn(move || frames.send(0, &[&frame(0, 40_000_000)]).unwrap())
    };
    let mut seen = Seen::default();
    seen.take(&receiver, |seen| seen.data.contains_key(&0));
    receiver.stop(0);
    assert_eq!(long.join().unwrap(), Sent::Abandoned);
    receiver.stop(0); // a second time, and for a stream that is over, it does nothing
    assert_eq!(host.frames.send(1, &[b"next"]).unwrap(), Sent::Whole);
    seen.take(&receiver, |seen| seen.ended == [1]);
    assert!(seen.reset.is_empty(), "nothing more is reported of a stopped stream");
    assert_eq!(seen.data.get(&1).map(Vec::as_slice), Some(&b"next"[..]));
    receiver.stop(1);
}
