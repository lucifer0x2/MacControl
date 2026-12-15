//! Two views whose streams arrive in pieces and in any order, one of them
//! with streams that the host abandons.

use super::tests::{wire, DESKTOP, WINDOW};
use super::*;
use crate::video::FrameKind;

const FRAMES: u32 = 40;
const ROUNDS: u64 = 300;

/// A small generator with a fixed seed, so that a failure comes back.
struct Chance(u64);

impl Chance {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
}

struct OnItsWay {
    stream: u64,
    bytes: Vec<u8>,
    sent: usize,
    /// Abandoned by the host once this much has arrived.
    cut: Option<usize>,
}

/// The streams of both views, opened in a random order that keeps each view's
/// own. The desktop's may be cut; its frames 10, 20 and 30 are key frames.
fn streams(chance: &mut Chance) -> Vec<OnItsWay> {
    let mut next = [(DESKTOP, 0), (WINDOW, 0)];
    let mut out = Vec::new();
    while next.iter().any(|(_, number)| *number < FRAMES) {
        let (key, number) = &mut next[chance.below(2)];
        if *number == FRAMES {
            continue;
        }
        let chain = if *key == DESKTOP { *number - *number % 10 } else { 0 };
        let kind = if *number == chain { FrameKind::Key } else { FrameKind::Delta };
        let bytes = wire(*key, *number, kind, chain);
        let cut = (*key == DESKTOP && chance.below(8) == 0).then(|| chance.below(bytes.len()));
        out.push(OnItsWay { stream: out.len() as u64, bytes, sent: 0, cut });
        *number += 1;
    }
    out
}

/// Delivers everything, with about `at_once` streams open at a time; returns
/// the numbers each view has shown.
fn deliver(chance: &mut Chance, at_once: usize) -> (Vec<u32>, Vec<u32>) {
    let mut frames = ViewFrames::new(Timing::default());
    frames.start(DESKTOP);
    frames.start(WINDOW);
    let mut waiting = streams(chance).into_iter();
    let mut open: Vec<OnItsWay> = Vec::new();
    let (mut desktop, mut window) = (Vec::new(), Vec::new());
    loop {
        while open.len() < at_once {
            let Some(next) = waiting.next() else { break };
            frames.on_stream(next.stream);
            open.push(next);
        }
        if open.is_empty() {
            return (desktop, window);
        }
        let at = chance.below(open.len());
        let stream = &mut open[at];
        let end = (stream.sent + 1 + chance.below(200)).min(stream.cut.unwrap_or(stream.bytes.len()));
        frames.on_data(0, stream.stream, &stream.bytes[stream.sent..end]);
        stream.sent = end;
        if stream.cut == Some(end) {
            frames.on_reset(open.remove(at).stream);
        } else if end == stream.bytes.len() {
            frames.on_end(open.remove(at).stream);
        }
        for step in frames.poll(0) {
            match step {
                ViewStep::Frame(DESKTOP, frame) => desktop.push(frame.info.number),
                ViewStep::Frame(WINDOW, frame) => window.push(frame.info.number),
                ViewStep::Stop { stream } => open.retain(|on_its_way| on_its_way.stream != stream),
                other => panic!("nothing is late and no time passes: {other:?}"),
            }
        }
    }
}

#[test]
fn a_view_shows_every_frame_whatever_becomes_of_the_other() {
    let mut passed_over = 0;
    for seed in 1..=ROUNDS {
        let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let at_once = 1 + chance.below(12);
        let (desktop, window) = deliver(&mut chance, at_once);
        assert_eq!(window, (0..FRAMES).collect::<Vec<_>>(), "seed {seed}, {at_once} at once");
        // The other shows no frame without the one before it, save key frames.
        for pair in desktop.windows(2) {
            assert!(pair[1] == pair[0] + 1 || (pair[1] > pair[0] && pair[1] % 10 == 0), "seed {seed}: {desktop:?}");
        }
        passed_over += FRAMES as usize - desktop.len();
    }
    assert!(passed_over > 0, "the test has to lose something");
}
