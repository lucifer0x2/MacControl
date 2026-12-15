//! Tests that need the hardware HEVC encoder and decoder of the Mac they run
//! on, so they are ignored by default:
//! `cargo test -p macremote-host -- --ignored --nocapture hw_`

use super::hw_support::{difference, luma, picture, Decoder};
use super::{EncodedFrame, Encoder};
use crate::stage::Encode;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: (usize, usize) = (1280, 720);
/// A correctly decoded picture differs from its source by less than this on
/// average; one decoded from the wrong reference by far more.
const SAME_PICTURE: f64 = 6.0;

struct Run {
    encoder: Encoder,
    frames: Arc<Mutex<Vec<EncodedFrame>>>,
    /// The source brightness of every picture submitted, by its time.
    sources: Vec<Vec<u8>>,
}

impl Run {
    fn new(bitrate: u32) -> Run {
        let frames: Arc<Mutex<Vec<EncodedFrame>>> = Arc::default();
        let sink = frames.clone();
        let encoder = Encoder::new(bitrate, 30, false, Arc::new(move |frame| sink.lock().unwrap().push(frame)));
        Run { encoder, frames, sources: Vec::new() }
    }

    /// Encodes the next picture and waits for the encoder's verdict on it.
    /// Returns the index of the frame it produced, if any.
    fn step(&mut self) -> Option<usize> {
        let time = self.sources.len();
        let image = picture(SIZE.0, SIZE.1, time);
        self.sources.push(luma(&image));
        let counters = self.encoder.counters();
        let before = counters.produced.load(Relaxed) + counters.dropped.load(Relaxed);
        let produced = counters.produced.load(Relaxed);
        self.encoder.encode(&image, time as u64 * 33_333);
        let deadline = Instant::now() + Duration::from_secs(2);
        while counters.produced.load(Relaxed) + counters.dropped.load(Relaxed) == before {
            assert!(Instant::now() < deadline, "the encoder did not answer for picture {time}");
            std::thread::sleep(Duration::from_millis(1));
        }
        (counters.produced.load(Relaxed) > produced).then(|| self.frames.lock().unwrap().len() - 1)
    }

    fn time_of(frame: &EncodedFrame) -> usize {
        (frame.capture_us as f64 / 33_333.0).round() as usize
    }
}

fn describe(frame: &EncodedFrame) -> String {
    format!(
        "t={:3} {:6} bytes{}{}{}",
        Run::time_of(frame),
        frame.data.len(),
        if frame.keyframe { " KEY" } else { "" },
        if frame.refreshed { " REFRESHED" } else { "" },
        frame.ltr_token.map(|t| format!(" token {t}")).unwrap_or_default(),
    )
}

/// The whole point of long-term references: after a frame is lost, the frame
/// made by a recovery request decodes to the right picture on a decoder that
/// never saw the lost frame nor the ones after it.
#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_a_recovery_frame_decodes_after_lost_frames() {
    const LOST_AT: usize = 60;
    const REPORTED_AT: usize = 63;
    let mut run = Run::new(4_000_000);
    for time in 0..90 {
        if time == REPORTED_AT {
            run.encoder.request_recovery();
        }
        if let Some(index) = run.step() {
            // The viewer confirms what it received, which is everything before the loss.
            let token = run.frames.lock().unwrap()[index].ltr_token;
            if let Some(token) = token.filter(|_| time < LOST_AT) {
                run.encoder.acknowledge(token);
            }
        }
    }
    let frames = run.frames.lock().unwrap();
    for frame in frames.iter().filter(|f| f.keyframe || f.refreshed || f.ltr_token.is_some()) {
        println!("{}", describe(frame));
    }
    assert!(frames[0].keyframe, "the first frame is a keyframe");
    assert!(frames.iter().any(|f| f.ltr_token.is_some()), "no frame asked to be confirmed");
    let recovery = frames
        .iter()
        .position(|f| Run::time_of(f) >= REPORTED_AT && (f.refreshed || f.keyframe))
        .expect("the recovery request produced no recovery frame");
    assert!(!frames[recovery].keyframe, "recovery fell back to a keyframe: {}", describe(&frames[recovery]));
    println!("recovery frame: {}", describe(&frames[recovery]));

    let check = |decoder: &Decoder, frame: &EncodedFrame| -> Result<f64, i32> {
        decoder.decode(&frame.data).map(|decoded| difference(&decoded, &run.sources[Run::time_of(frame)]))
    };
    // The viewer: everything before the loss, then from the recovery frame on.
    let viewer = Decoder::new(&frames[0].parameter_sets);
    let mut worst: f64 = 0.0;
    for frame in frames.iter().take_while(|f| Run::time_of(f) < LOST_AT).chain(&frames[recovery..]) {
        let off =
            check(&viewer, frame).unwrap_or_else(|status| panic!("decode failed with {status}: {}", describe(frame)));
        assert!(off < SAME_PICTURE, "wrong picture (off by {off:.1}): {}", describe(frame));
        worst = worst.max(off);
    }
    println!("viewer: every frame shown is within {worst:.2} of its source");

    // For contrast: a decoder that drops only the lost frame and carries on.
    let naive = Decoder::new(&frames[0].parameter_sets);
    let mut outcomes = Vec::new();
    for frame in frames.iter().filter(|f| Run::time_of(f) != LOST_AT).take_while(|f| Run::time_of(f) < REPORTED_AT) {
        let outcome = check(&naive, frame);
        if Run::time_of(frame) > LOST_AT {
            outcomes.push(format!("{outcome:.1?}"));
        }
    }
    println!("without recovery, the frames after the lost one: {}", outcomes.join(", "));
}

/// How the encoder hands out tokens when every one of them is confirmed at
/// once, and what a recovery frame costs against an ordinary frame and a
/// keyframe. Prints; asserts only that it works at all.
#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_tokens_and_the_cost_of_recovery() {
    let mut run = Run::new(4_000_000);
    for time in 0..300 {
        if time > 0 && time % 50 == 0 {
            run.encoder.request_recovery();
        }
        if time == 275 {
            run.encoder.request_keyframe();
        }
        if let Some(index) = run.step() {
            if let Some(token) = run.frames.lock().unwrap()[index].ltr_token {
                run.encoder.acknowledge(token);
            }
        }
    }
    let frames = run.frames.lock().unwrap();
    let counters = run.encoder.counters();
    println!("produced {}, dropped {}", counters.produced.load(Relaxed), counters.dropped.load(Relaxed));
    for frame in frames.iter().filter(|f| f.keyframe || f.refreshed || f.ltr_token.is_some()) {
        println!("{}", describe(frame));
    }
    let plain: Vec<usize> = frames.iter().filter(|f| !f.keyframe && !f.refreshed).map(|f| f.data.len()).collect();
    println!("ordinary frames: mean {} bytes", plain.iter().sum::<usize>() / plain.len().max(1));
    assert!(frames.iter().filter(|f| f.refreshed).count() >= 4, "recovery requests were not honoured");
}

#[test]
#[ignore = "needs a hardware HEVC encoder"]
fn hw_after_a_pause_the_stream_starts_anew_and_nothing_old_is_in_it() {
    let mut run = Run::new(8_000_000);
    for _ in 0..5 {
        run.step();
    }
    run.encoder.pause();
    let before = run.frames.lock().unwrap().len();
    // A picture the capture still delivers, and a request that waits for one.
    run.encoder.encode(&picture(SIZE.0, SIZE.1, 99), 99 * 33_333);
    run.encoder.request_keyframe();
    run.encoder.resume();
    std::thread::sleep(super::STILL_AFTER * 2);
    run.encoder.encode_again_if_requested(100 * 33_333);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(run.frames.lock().unwrap().len(), before, "there is no picture to repeat");
    let first = (0..10).find_map(|_| run.step()).expect("a frame");
    let frames = run.frames.lock().unwrap();
    assert_eq!(first, before);
    assert!(frames[first].keyframe && frames[first].parameter_sets.len() >= 3);
    assert!(Run::time_of(&frames[first]) < 99);
}
