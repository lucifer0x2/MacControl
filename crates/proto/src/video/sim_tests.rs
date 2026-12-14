//! Host and viewer logic together over a simulated path that loses datagrams:
//! whatever is lost, the viewer only ever shows frames a decoder could take,
//! and once the path is clean again the picture catches up.

use super::{parse, split, Assembler, Event, FrameInfo, FrameKind, SentFrames, Timing, FRAGMENT_HEADER_LEN};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

const ONE_WAY_MS: u64 = 8;
const FRAME_EVERY_MS: u64 = 33;
/// The host sends a frame again as a whole only if it went out this long ago.
const RESEND_RESTART_AFTER_MS: u64 = 60;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn chance(&mut self, probability: f64) -> bool {
        (self.next() % 1_000_000) as f64 / 1_000_000.0 < probability
    }
}

#[derive(Default)]
struct Outcome {
    produced: u32,
    shown: Vec<u32>,
    resend_requests: u32,
    recover_requests: u32,
    recovery_frames: u32,
    /// The newest frame shown, at each millisecond.
    newest_shown_at: Vec<Option<u32>>,
}

/// Runs a session of `duration_ms`; `loss(now_ms)` is the share of datagrams
/// from host to viewer lost at that moment.
fn run(duration_ms: u64, seed: u64, loss: impl Fn(u64) -> f64) -> Outcome {
    let mut random = Random(seed);
    let mut outcome = Outcome::default();
    let (mut sent, mut assembler) = (SentFrames::default(), Assembler::new(Timing::default()));
    let mut bodies: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    // What is in flight, by arrival time.
    let mut to_viewer: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
    let mut to_host: VecDeque<(u64, Event)> = VecDeque::new();
    let (mut chain, mut recovery_wanted, mut last_restart) = (0u32, false, 0u32);
    let mut decoder: Option<(u32, u32)> = None;

    for now in 0..duration_ms {
        // The viewer's requests reach the host.
        while to_host.front().is_some_and(|(at, _)| *at <= now) {
            let again = match to_host.pop_front().expect("checked").1 {
                Event::Resend { frame, fragments } => sent.fragments(frame, &fragments),
                Event::Recover { from } if last_restart >= from => match sent.restart_from(from) {
                    Some((number, at)) if now - at >= RESEND_RESTART_AFTER_MS => sent.fragments(number, &[]),
                    _ => Vec::new(),
                },
                Event::Recover { .. } => {
                    recovery_wanted = true;
                    Vec::new()
                }
                Event::Frame(_) => unreachable!(),
            };
            for datagram in again {
                if !random.chance(loss(now)) {
                    to_viewer.push_back((now + ONE_WAY_MS, datagram));
                }
            }
        }
        // The host produces a frame.
        if now % FRAME_EVERY_MS == 0 {
            let number = outcome.produced;
            outcome.produced += 1;
            let kind = match (number, std::mem::take(&mut recovery_wanted)) {
                (0, _) => FrameKind::Key,
                (_, true) => FrameKind::Recovery,
                _ => FrameKind::Delta,
            };
            if kind != FrameKind::Delta {
                (chain, last_restart) = (number, number);
                outcome.recovery_frames += (kind == FrameKind::Recovery) as u32;
            }
            let info = FrameInfo { number, chain, capture_us: now * 1000, kind, confirm: false };
            let body: Vec<u8> = (0..(1 + random.next() % 4_000)).map(|i| (i + number as u64) as u8).collect();
            let datagrams = Arc::new(split(&info, &body, 100 + FRAGMENT_HEADER_LEN));
            bodies.insert(number, body);
            sent.insert(now, info, None, datagrams.clone());
            sent.progress(number, datagrams.len());
            for datagram in datagrams.iter() {
                if !random.chance(loss(now)) {
                    to_viewer.push_back((now + ONE_WAY_MS, datagram.clone()));
                }
            }
        }
        // Datagrams reach the viewer. Resent ones can overtake, so pick by time.
        to_viewer.make_contiguous().sort_by_key(|(at, _)| *at);
        let mut may_act = assembler.waiting();
        while to_viewer.front().is_some_and(|(at, _)| *at <= now) {
            may_act = true;
            let datagram = to_viewer.pop_front().expect("checked").1;
            assembler.on_fragment(now, &parse(&datagram).expect("a well-formed datagram"));
        }
        let events = assembler.poll(now);
        assert!(may_act || events.is_empty(), "{events:?} at {now} ms although it waited for nothing");
        for event in events {
            match event {
                Event::Frame(frame) => {
                    let info = frame.info;
                    assert_eq!(frame.body, bodies[&info.number], "frame {} was put together wrongly", info.number);
                    if info.kind == FrameKind::Delta {
                        assert_eq!(
                            decoder,
                            Some((info.number - 1, info.chain)),
                            "frame {} cannot be decoded",
                            info.number
                        );
                    }
                    decoder = Some((info.number, info.chain));
                    outcome.shown.push(info.number);
                }
                Event::Resend { .. } => {
                    outcome.resend_requests += 1;
                    to_host.push_back((now + ONE_WAY_MS, event));
                }
                Event::Recover { .. } => {
                    outcome.recover_requests += 1;
                    to_host.push_back((now + ONE_WAY_MS, event));
                }
            }
        }
        outcome.newest_shown_at.push(outcome.shown.last().copied());
    }
    outcome
}

/// The newest frame that had time to arrive before the run ended is on screen.
fn caught_up(outcome: &Outcome) -> bool {
    outcome.shown.last().is_some_and(|newest| *newest + 2 >= outcome.produced)
}

#[test]
fn a_clean_path_shows_every_frame_and_asks_for_nothing() {
    let outcome = run(5_000, 1, |_| 0.0);
    assert_eq!(outcome.produced, 152);
    assert_eq!(outcome.shown, (0..outcome.produced).collect::<Vec<_>>());
    assert_eq!((outcome.resend_requests, outcome.recover_requests, outcome.recovery_frames), (0, 0, 0));
}

#[test]
fn scattered_loss_is_repaired_by_resending() {
    for seed in 1..=20 {
        let outcome = run(10_000, seed, |now| if now < 9_000 { 0.05 } else { 0.0 });
        let shown = outcome.shown.len() as f64 / outcome.produced as f64;
        assert!(shown > 0.95, "seed {seed}: only {:.0}% of the frames were shown", shown * 100.0);
        assert!(outcome.resend_requests > 0);
        assert!(caught_up(&outcome), "seed {seed}: the picture did not catch up");
    }
}

#[test]
fn a_blackout_ends_in_a_recovery_frame_soon_after_the_path_returns() {
    for seed in 1..=20 {
        let outcome = run(4_000, seed, |now| if (1_000..1_400).contains(&now) { 1.0 } else { 0.0 });
        assert!(outcome.recover_requests >= 1 && outcome.recovery_frames >= 1, "seed {seed}");
        // By 300 ms after the blackout a frame produced after it is on screen.
        let produced_by_then = (1_400 / FRAME_EVERY_MS) as u32;
        let newest = outcome.newest_shown_at[1_700].expect("something was shown");
        assert!(newest > produced_by_then, "seed {seed}: frame {newest} is the newest at 1.7 s");
        assert!(caught_up(&outcome), "seed {seed}: the picture did not catch up");
        assert!(
            outcome.recovery_frames <= 3,
            "seed {seed}: {} recovery frames for one blackout",
            outcome.recovery_frames
        );
    }
}

#[test]
fn heavy_loss_never_shows_a_frame_the_decoder_could_not_take() {
    for seed in 1..=20 {
        let outcome = run(8_000, seed, |now| if now < 6_000 { 0.3 } else { 0.0 });
        assert!(outcome.shown.len() > 20, "seed {seed}: nothing got through");
        assert!(caught_up(&outcome), "seed {seed}: the picture did not catch up");
    }
}

#[test]
fn losing_the_very_first_frame_is_recovered_from() {
    for seed in 1..=20 {
        let outcome = run(3_000, seed, |now| if now < 150 { 1.0 } else { 0.0 });
        assert!(caught_up(&outcome), "seed {seed}: the picture did not catch up");
    }
}
