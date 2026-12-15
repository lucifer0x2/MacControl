use super::*;
use crate::stage::{EncodedSink, Encoder, EncoderSettings};
use crate::synthetic::encoder::{read, FakeEncoder};
use crate::synthetic::pictures::{draw, noise, Mark};
use crate::synthetic::World;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

struct Test {
    owed: Arc<Owed>,
    encoder: FakeEncoder,
    world: Arc<Mutex<World>>,
    /// Which picture each frame is of, and its time.
    out: mpsc::Receiver<(u32, u64)>,
}

impl Test {
    fn new() -> Test {
        let (owed, world) = (Arc::new(Owed::default()), Arc::new(Mutex::new(World::new((64, 64)))));
        let (tell, out) = mpsc::channel();
        let answered = owed.clone();
        let sink: EncodedSink = Arc::new(move |frame| {
            answered.came_out(frame.capture_us);
            tell.send((read(&frame.data).unwrap().0.count, frame.capture_us)).unwrap();
        });
        let settings = EncoderSettings { bitrate: 1_000_000, fps: 60, chroma_444: false };
        Test { owed, encoder: FakeEncoder::new(settings, false, world.clone(), sink), world, out }
    }

    fn picture(&self, count: u32, at: u64, room: bool) {
        let image = draw((64, 64), false, Mark { source: 0, run: 1, count });
        assert_eq!(self.owed.take(&image, &self.encoder, || at, room), room);
    }

    fn settle(&self, at: u64, room: bool) -> Vec<(u32, u64)> {
        self.owed.settle(&self.encoder, at, room);
        self.out.try_iter().collect()
    }
}

#[test]
fn a_picture_without_room_waits_and_only_the_newest_one() {
    let test = Test::new();
    test.picture(1, 0, true);
    test.picture(2, 10, false);
    test.picture(3, 20, false);
    assert_eq!(test.settle(30, false), [(1, 0)]);
    assert_eq!(test.settle(1_000_000, false), []);
    assert_eq!(test.settle(1_000_010, true), [(3, 1_000_010)], "as soon as there is room");
    assert_eq!(test.settle(9_000_000, true), [], "and once");
}

#[test]
fn a_picture_that_the_encoder_dropped_is_handed_over_again() {
    let test = Test::new();
    test.world.lock().unwrap().drops = 2;
    test.picture(1, 0, true);
    assert_eq!(test.settle(AGAIN_AFTER_US - 1, true), [], "it may still come");
    assert_eq!(test.settle(AGAIN_AFTER_US, true), []);
    assert_eq!(test.settle(AGAIN_AFTER_US + 1, true), []);
    assert_eq!(test.settle(2 * AGAIN_AFTER_US, true), [(1, 2 * AGAIN_AFTER_US)]);
    assert_eq!(test.settle(9 * AGAIN_AFTER_US, true), []);
}

#[test]
fn a_key_frame_is_made_of_the_newest_picture_and_not_of_one_before_it() {
    let test = Test::new();
    test.picture(1, 0, true);
    test.picture(2, 10, false);
    assert_eq!(test.out.try_recv(), Ok((1, 0)));
    test.encoder.request_keyframe();
    assert_eq!(test.settle(500_000, false), [], "the first picture is out of date");
    assert_eq!(test.settle(600_000, true), [(2, 600_000)]);
    // With nothing missing the encoder repeats its last picture on request.
    test.encoder.request_keyframe();
    assert_eq!(test.settle(700_000, true), [(2, 700_000)]);
}

#[test]
fn what_is_forgotten_is_not_made_up_for() {
    let test = Test::new();
    test.picture(1, 0, false);
    test.owed.forget();
    assert_eq!(test.settle(1_000_000, true), []);
}

/// The encoder itself, with far too little bitrate for what it gets.
#[test]
#[ignore = "needs a hardware HEVC encoder"]
fn hw_the_last_picture_comes_out_although_the_encoder_drops_many() {
    const ROUNDS: u32 = 10;
    let owed = Arc::new(Owed::default());
    let answered = owed.clone();
    let sink: EncodedSink = Arc::new(move |frame| answered.came_out(frame.capture_us));
    let encoder = Encoder::new(1_000_000, 30, false, sink);
    let started = Instant::now();
    let now = || started.elapsed().as_micros() as u64;
    let (mut dropped_last, mut waits) = (0, Vec::new());
    for round in 0..ROUNDS {
        let mut last = 0;
        for picture in 0..15 {
            let image = noise(640, 400, round * 100 + picture);
            last = now();
            owed.take(&image, &encoder, || last, true);
            std::thread::sleep(Duration::from_millis(30));
        }
        // Now all stands still.
        let still = Instant::now();
        std::thread::sleep(Duration::from_millis(60));
        dropped_last += u32::from(owed.out_us.load(SeqCst) <= last);
        while owed.out_us.load(SeqCst) <= last {
            assert!(still.elapsed() < Duration::from_secs(10), "round {round}");
            std::thread::sleep(Duration::from_millis(50));
            owed.settle(&encoder, now(), true);
        }
        waits.push(still.elapsed().as_millis());
    }
    let counters = encoder.counters();
    let (produced, dropped) = (counters.produced.load(SeqCst), counters.dropped.load(SeqCst));
    println!("{produced} frames, {dropped} dropped; the last picture was dropped in {dropped_last} of {ROUNDS} rounds");
    println!("it came out after {waits:?} ms");
}
