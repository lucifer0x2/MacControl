//! The same sessions with the Mac's own HEVC encoder. Every frame is decoded
//! and the mark read off the decoded picture. Ignored by default:
//! `cargo test -p macremote-host -- --ignored --nocapture --test-threads=1 hw_`

use super::viewer::SOLE;
use super::*;
use crate::encoder::hw_support::Decoder;
use crate::stage::{Encode, Encoder, Points};
use crate::synthetic::pictures::{self, Mark};
use std::collections::BTreeMap;

const LARGE: (u32, u32) = (1920, 1200);

/// Two windows and a display of ordinary sizes, 60 pictures a second.
fn real_mac() -> SyntheticMac {
    let mac = SyntheticMac::new(LARGE, &board());
    mac.with(|world| {
        world.windows.insert(LETTER, Window::new(800.0, 600.0));
        world.windows.insert(PAGE, Window::new(500.0, 400.0));
    });
    mac
}

/// Decoders as a viewer has them: one for every start of a view.
#[derive(Default)]
struct Decoders {
    views: BTreeMap<ViewKey, (Decoder, (u32, u32))>,
}

impl Decoders {
    fn mark(&mut self, frame: &Shown) -> Mark {
        if frame.keyframe {
            self.views.insert(frame.key, (Decoder::new(&frame.parameter_sets), frame.size));
        }
        let (decoder, (width, height)) = &self.views[&frame.key];
        let (width, height) = (*width as usize, *height as usize);
        let bright = decoder.decode(&frame.data).unwrap_or_else(|e| panic!("{} {}: {e}", frame.key, frame.number));
        let mark = pictures::read_brightness(width, height, |x, y| bright[y * width + x]);
        mark.unwrap_or_else(|| panic!("no mark on {} {}", frame.key, frame.number))
    }
}

fn print_times(what: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |percent: usize| times[(times.len() - 1) * percent / 100].as_secs_f64() * 1e3;
    println!("  {what}: median {:.0} ms, longest {:.0} ms of {}", at(50), at(100), times.len());
}

#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_the_desktop_is_toggled_ten_times_beside_a_window() {
    for mode in MODES {
        println!("video as {}", mode.describe());
        let mut session = Session::with_views(real_mac(), mode);
        let window = session.start_window(LETTER, view(1, 1));
        session.viewer.send(Message::FocusView(Some(window)));
        session.viewer.frame(window);
        let (mut first, mut answer) = (Vec::new(), Vec::new());
        for generation in 1..=10 {
            let asked = Instant::now();
            let desktop = session.start_desktop(generation);
            session.viewer.frame(desktop);
            first.push(asked.elapsed());
            session.viewer.frames(desktop, 20);
            let asked = Instant::now();
            session.stop(desktop);
            answer.push(asked.elapsed());
            let (stopped, before) = (session.report(0), session.report(1));
            session.until("the window goes on", |session| session.report(1).frames >= before.frames + 20);
            assert_eq!(session.report(0), stopped, "the desktop stands still");
        }
        session.viewer.frames(window, 1);
        let mut decoders = Decoders::default();
        for generation in 1..=10 {
            for frame in session.viewer.shown(desktop(generation)) {
                let mark = decoders.mark(frame);
                assert_eq!((u32::from(mark.source), u32::from(mark.run)), (DISPLAY, generation));
            }
        }
        let frames = session.viewer.shown(window);
        let marks: Vec<Mark> = frames.iter().map(|frame| decoders.mark(frame)).collect();
        assert!(marks.iter().all(|mark| (u32::from(mark.source), mark.run) == (LETTER, 1)));
        assert!(marks.windows(2).all(|pair| pair[0].count < pair[1].count));
        let numbers_run_on = frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number);
        let sizes: Vec<_> =
            frames.iter().filter(|frame| frame.keyframe).map(|frame| (frame.number, frame.size)).collect();
        println!("  window: {} frames without a gap: {numbers_run_on}, key frames {sizes:?}", frames.len());
        assert!(mode != VideoMode::Stream || numbers_run_on);
        print_times("from the start of the desktop to its first frame", first);
        print_times("from its stop to the answer", answer);
        println!("  {:?}\n  {:?}", session.report(0), session.report(1));
        session.end();
    }
}

#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_a_window_in_a_new_size_is_decoded_from_the_frame_that_was_named() {
    for mode in MODES {
        let mut session = Session::with_views(real_mac(), mode);
        let key = session.start_window(LETTER, view(1, 1));
        session.viewer.frames(key, 10);
        let mut first = 0;
        for (number, (width, height)) in [(640.0, 500.0), (900.0, 500.0), (333.0, 777.0)].into_iter().enumerate() {
            let changed = Instant::now();
            let points = Points { width, height };
            session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().points = points);
            let state = loop {
                let state = session.state(key);
                if state.geometry == number as u32 + 1 {
                    break state;
                }
            };
            let expected = (width as u32 * 2, height as u32 * 2);
            assert_eq!((state.pixels.width(), state.pixels.height()), expected);
            // Outside the ordered stream it can come before the state does.
            let named = |session: &Session| {
                let shown = session.viewer.shown(key);
                shown.iter().find(|frame| frame.number == state.first_frame).map(|frame| (frame.keyframe, frame.size))
            };
            while named(&session).is_none() {
                session.viewer.frame(key);
            }
            println!("{mode:?}: {expected:?} after {:.0} ms", changed.elapsed().as_secs_f64() * 1e3);
            assert_eq!(named(&session), Some((true, expected)));
            first = state.first_frame;
        }
        session.viewer.frames(key, 10);
        let mut decoders = Decoders::default();
        let frames = session.viewer.shown(key);
        assert!(frames.iter().any(|frame| frame.number > first));
        assert!(frames.iter().all(|frame| u32::from(decoders.mark(frame).source) == LETTER));
        session.end();
    }
}

#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_four_views_at_once_are_all_decoded() {
    let mac = real_mac();
    mac.with(|world| world.windows.insert(13, Window::new(700.0, 500.0)));
    let mut session = Session::with_views(mac, VideoMode::FrameStreams);
    let mut keys = vec![(session.start_desktop(1), DISPLAY)];
    for (number, window) in [LETTER, PAGE, 13].into_iter().enumerate() {
        keys.push((session.start_window(window, view(number as u16 + 1, 1)), window));
    }
    session.viewer.send(Message::FocusView(Some(keys[1].0)));
    let before = session.monitor.views();
    session.viewer.watch(Duration::from_secs(3));
    let mut decoders = Decoders::default();
    for ((key, source), before) in keys.iter().zip(before) {
        let frames = session.viewer.shown(*key);
        assert!(frames.iter().all(|frame| u32::from(decoders.mark(frame).source) == *source));
        let after = session.report(key.view);
        let seconds = 3.0;
        println!(
            "view {key}: {:.0} frames/s, {:.2} Mbps",
            (after.frames - before.frames) as f64 / seconds,
            (after.bytes - before.bytes) as f64 * 8.0 / seconds / 1e6
        );
        assert!(after.frames > before.frames + 10, "no view is shut out");
    }
    session.end();
}

#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_a_viewer_without_views_decodes_the_display_across_a_pause() {
    for mode in MODES {
        let mut session = Session::begin(real_mac(), Views::Off, options(mode));
        session.viewer.frames(SOLE, 30);
        let mut decoders = Decoders::default();
        if mode == VideoMode::Stream {
            session.viewer.send(Message::Pause { lock_screen: false });
            session.viewer.watch(A_WHILE);
            session.viewer.send(Message::Resume);
            let next = loop {
                let frame = session.viewer.frame(SOLE);
                if decoders.views.is_empty() && frame.keyframe {
                    break frame;
                }
            };
            assert_eq!(decoders.mark(&next).run, 2, "from the capture after the pause");
            session.viewer.frames(SOLE, 10);
        }
        let mut decoders = Decoders::default();
        for frame in session.viewer.shown(SOLE) {
            assert_eq!((u32::from(decoders.mark(frame).source), frame.size), (DISPLAY, LARGE));
        }
        println!("{mode:?}: {} frames", session.viewer.shown(SOLE).len());
        session.end();
    }
}

/// How small a window may be. Prints; a size that fails is reported to the
/// viewer as `EncoderFailed`.
#[test]
#[ignore = "needs a hardware HEVC encoder"]
fn hw_sizes_the_encoder_takes() {
    for size in [(16, 16), (32, 32), (64, 64), (66, 40), (130, 34), (200, 60), (400, 20), (8192, 4320), (9000, 1000)] {
        let frames = Arc::new(AtomicU32::new(0));
        let made = frames.clone();
        let encoder = Encoder::new(2_000_000, 30, false, Arc::new(move |_| _ = made.fetch_add(1, Relaxed)));
        for time in 0..5 {
            encoder.encode(&pictures::plain(size.0, size.1), time * 33_333);
        }
        encoder.pause();
        let failures = encoder.counters().failures.load(Relaxed);
        println!("{size:?}: {} frames, {failures} failures", frames.load(Relaxed));
    }
}
