//! The host's memory of the frames it sent a moment ago: their fragments, to
//! send some again, and what the encoder needs to know once the viewer has
//! confirmed one.

use super::fragment::{FrameInfo, FrameKind};
use std::collections::VecDeque;
use std::sync::Arc;

/// Longer than the viewer keeps asking for a fragment.
const KEEP_MS: u64 = 1_000;
const MAX_BYTES: usize = 16 * 1024 * 1024;
/// On a still screen the newest frames are the only ones there are, however old.
const ALWAYS_KEPT: usize = 8;

struct Sent {
    info: FrameInfo,
    token: Option<i64>,
    sent_ms: u64,
    bytes: usize,
    fragments: Arc<Vec<Vec<u8>>>,
    /// How many of the fragments have gone out for the first time.
    progress: usize,
}

#[derive(Default)]
pub struct SentFrames {
    frames: VecDeque<Sent>,
    bytes: usize,
}

impl SentFrames {
    /// Remembers a frame that is about to be sent; report each fragment that
    /// has gone out with `progress`. `token` is what the encoder wants back
    /// when the viewer confirms the frame.
    pub fn insert(&mut self, now_ms: u64, info: FrameInfo, token: Option<i64>, fragments: Arc<Vec<Vec<u8>>>) {
        if info.kind == FrameKind::Key {
            // A key frame starts over: the encoder no longer knows the frames before it.
            self.frames.iter_mut().for_each(|sent| sent.token = None);
        }
        let bytes = fragments.iter().map(Vec::len).sum();
        self.bytes += bytes;
        self.frames.push_back(Sent { info, token, sent_ms: now_ms, bytes, fragments, progress: 0 });
        while self.frames.len() > 1 {
            let oldest = &self.frames[0];
            let old = now_ms.saturating_sub(oldest.sent_ms) > KEEP_MS && self.frames.len() > ALWAYS_KEPT;
            if !old && self.bytes <= MAX_BYTES {
                break;
            }
            self.bytes -= oldest.bytes;
            self.frames.pop_front();
        }
    }

    /// The first `count` fragments of this frame have been sent.
    pub fn progress(&mut self, number: u32, count: usize) {
        if let Some(sent) = self.frames.iter_mut().rev().find(|sent| sent.info.number == number) {
            sent.progress = count;
        }
    }

    fn find(&self, number: u32) -> Option<&Sent> {
        self.frames.iter().rev().find(|sent| sent.info.number == number)
    }

    /// The fragments with these indexes, or all of them for an empty list;
    /// only those that have gone out already, the others are still on their
    /// way for the first time. Nothing for a frame that is not remembered.
    pub fn fragments(&self, number: u32, wanted: &[u16]) -> Vec<Vec<u8>> {
        let Some(sent) = self.find(number) else { return Vec::new() };
        let gone_out = &sent.fragments[..sent.progress.min(sent.fragments.len())];
        if wanted.is_empty() {
            return gone_out.to_vec();
        }
        wanted.iter().filter_map(|index| gone_out.get(*index as usize).cloned()).collect()
    }

    /// The encoder's token of a frame the viewer confirmed, if it still counts.
    pub fn token(&self, number: u32) -> Option<i64> {
        self.find(number).and_then(|sent| sent.token)
    }

    /// The newest key or recovery frame numbered `from` or above, and when it
    /// was sent.
    pub fn restart_from(&self, from: u32) -> Option<(u32, u64)> {
        let restart = |sent: &&Sent| sent.info.kind != FrameKind::Delta && sent.info.number >= from;
        self.frames.iter().rev().find(restart).map(|sent| (sent.info.number, sent.sent_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(number: u32, kind: FrameKind) -> FrameInfo {
        let chain = if kind == FrameKind::Delta { 0 } else { number };
        FrameInfo { number, chain, capture_us: 0, kind, confirm: true }
    }

    fn fragments(count: usize, size: usize) -> Arc<Vec<Vec<u8>>> {
        Arc::new((0..count).map(|i| vec![i as u8; size]).collect())
    }

    /// Inserts a frame and reports all of it as sent.
    fn add(sent: &mut SentFrames, now_ms: u64, info: FrameInfo, token: Option<i64>, fragments: Arc<Vec<Vec<u8>>>) {
        let count = fragments.len();
        sent.insert(now_ms, info, token, fragments);
        sent.progress(info.number, count);
    }

    #[test]
    fn fragments_are_found_by_frame_and_index() {
        let mut sent = SentFrames::default();
        add(&mut sent, 0, info(0, FrameKind::Key), None, fragments(3, 10));
        add(&mut sent, 5, info(1, FrameKind::Delta), None, fragments(2, 10));
        assert_eq!(sent.fragments(0, &[2, 0]), vec![vec![2; 10], vec![0; 10]]);
        assert_eq!(sent.fragments(1, &[]).len(), 2);
        // An index the frame does not have, and a frame that is unknown.
        assert_eq!(sent.fragments(1, &[1, 7]), vec![vec![1; 10]]);
        assert!(sent.fragments(9, &[]).is_empty());
    }

    #[test]
    fn fragments_not_yet_sent_once_are_not_sent_again() {
        let mut sent = SentFrames::default();
        sent.insert(0, info(0, FrameKind::Key), None, fragments(4, 10));
        assert!(sent.fragments(0, &[]).is_empty());
        sent.progress(0, 2);
        assert_eq!(sent.fragments(0, &[0, 1, 2, 3]).len(), 2);
        assert_eq!(sent.fragments(0, &[]).len(), 2);
    }

    #[test]
    fn old_frames_are_forgotten_but_never_the_newest_few() {
        let mut sent = SentFrames::default();
        for number in 0..20u32 {
            add(&mut sent, number as u64 * 100, info(number, FrameKind::Delta), None, fragments(1, 10));
        }
        // At 1900 ms, frames sent before 900 ms are gone.
        assert!(sent.fragments(8, &[]).is_empty());
        assert_eq!(sent.fragments(9, &[]).len(), 1);

        // A still screen: 30 s later one more frame; the newest eight stay.
        add(&mut sent, 31_900, info(20, FrameKind::Delta), None, fragments(1, 10));
        assert!(sent.fragments(12, &[]).is_empty());
        assert_eq!(sent.fragments(13, &[]).len(), 1);
    }

    #[test]
    fn a_size_limit_applies_as_well() {
        let mut sent = SentFrames::default();
        for number in 0..5u32 {
            add(&mut sent, 0, info(number, FrameKind::Delta), None, fragments(5, 1024 * 1024));
        }
        assert!(sent.fragments(1, &[]).is_empty());
        assert_eq!(sent.fragments(2, &[]).len(), 5);
        // One frame larger than the limit is still kept while it is the newest.
        add(&mut sent, 0, info(5, FrameKind::Delta), None, fragments(20, 1024 * 1024));
        assert!(sent.fragments(4, &[]).is_empty());
        assert_eq!(sent.fragments(5, &[3]).len(), 1);
    }

    #[test]
    fn tokens_end_with_the_next_key_frame() {
        let mut sent = SentFrames::default();
        sent.insert(0, info(0, FrameKind::Key), Some(70), fragments(1, 1));
        sent.insert(0, info(1, FrameKind::Delta), None, fragments(1, 1));
        sent.insert(0, info(2, FrameKind::Recovery), Some(72), fragments(1, 1));
        assert_eq!((sent.token(0), sent.token(1), sent.token(2), sent.token(3)), (Some(70), None, Some(72), None));
        sent.insert(0, info(3, FrameKind::Key), Some(1), fragments(1, 1));
        assert_eq!((sent.token(0), sent.token(2), sent.token(3)), (None, None, Some(1)));
    }

    #[test]
    fn the_newest_restart_at_or_above_a_number_is_found() {
        let mut sent = SentFrames::default();
        sent.insert(10, info(0, FrameKind::Key), None, fragments(1, 1));
        sent.insert(20, info(1, FrameKind::Delta), None, fragments(1, 1));
        sent.insert(30, info(2, FrameKind::Recovery), None, fragments(1, 1));
        sent.insert(40, info(3, FrameKind::Delta), None, fragments(1, 1));
        assert_eq!(sent.restart_from(0), Some((2, 30)));
        assert_eq!(sent.restart_from(2), Some((2, 30)));
        assert_eq!(sent.restart_from(3), None);
    }
}
