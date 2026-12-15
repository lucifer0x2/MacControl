//! The viewer's side of video on a stream per frame: hands frames to the
//! decoder in an order it can take, and decides when the picture is too far
//! behind to keep waiting.
//!
//! The transport repairs what is lost inside a stream and delivers each
//! stream's bytes in order, so there is nothing to ask for again. Streams are
//! opened in the order of the frames and the transport reports every one of
//! them, also those nothing has arrived of yet. What is left to decide:
//!
//! - A delta frame is shown once it is whole and the frame before it was
//!   shown. A whole key or recovery frame is shown at once when the frames
//!   before it are not ready; their streams are stopped.
//! - A frame whose stream the host abandoned never comes, so every frame
//!   built on it is dropped and a recovery frame asked for (`Step::Recover`).
//! - When the oldest wanted frame is `Timing::behind_ms` late, the host is
//!   asked to skip ahead with the same message. Frames that still arrive in
//!   order are shown until the host's answer has replaced them.
//!
//! In a session with views there is one of these per view, and a stream's
//! first bytes say whose it is. Until they are there it may be anyone's, so
//! the caller names the oldest such stream (`poll_among`): a frame that seems
//! to have a gap before it waits for that stream, and nothing else does.
//! `ViewFrames` takes care of this.
//!
//! Pure logic: the caller passes the time and carries the steps out.

mod baseline;
mod mend;
mod slot;

use super::assembler::{Frame, Timing};
use super::fragment::{FrameInfo, FrameKind};
use baseline::Baseline;
use slot::Slot;
use std::collections::BTreeMap;

/// More streams than this at once means something is wrong.
const MAX_PENDING: usize = 256;
const MAX_PENDING_BYTES: usize = 48 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The next frame for the decoder.
    Frame(Frame),
    /// Stop receiving this stream: nobody wants the rest of it.
    Stop { stream: u64 },
    /// Send `Message::Recover`.
    Recover { from: u32 },
}

pub struct Sequencer {
    timing: Timing,
    /// Streams that may still yield a frame, by the order they were opened in.
    slots: BTreeMap<u64, Slot>,
    /// The frame numbered `next_number - 1` went to the decoder, so the one
    /// after it can follow.
    intact: bool,
    /// The chain the frames given to the decoder belong to.
    chain: u32,
    next_number: u32,
    /// One past the highest frame number any header has shown.
    seen_end: u32,
    baseline: Baseline,
    /// When a recovery was last asked for, or the first stream was heard of.
    asked_ms: Option<u64>,
    /// A frame went to the decoder later than `behind_ms`.
    shown_late: bool,
    /// The host was asked to skip ahead: its answer goes before older frames.
    skipping: bool,
    lost: u32,
    /// Streams to stop, noted since the last poll.
    stops: Vec<u64>,
    /// The oldest stream that may be one of ours or not, as of this poll.
    unclaimed: Option<u64>,
}

impl Sequencer {
    pub fn new(timing: Timing) -> Sequencer {
        Sequencer {
            timing,
            slots: BTreeMap::new(),
            intact: false,
            chain: 0,
            next_number: 0,
            seen_end: 0,
            baseline: Baseline::default(),
            asked_ms: None,
            shown_late: false,
            skipping: false,
            lost: 0,
            stops: Vec::new(),
            unclaimed: None,
        }
    }

    /// A new one that takes the frames numbered `first` and above: those below
    /// are from before a pause, and neither shown nor missed.
    pub fn starting_at(self, first: u32) -> Sequencer {
        Sequencer { next_number: first, seen_end: first, ..self }
    }

    /// The waits to go by from now on, as the path's round-trip time changes.
    pub fn set_timing(&mut self, timing: Timing) {
        self.timing = timing;
    }

    /// Frames passed over since the last call.
    pub fn take_lost(&mut self) -> u32 {
        std::mem::take(&mut self.lost)
    }

    /// For traces: where the sequencer stands.
    pub fn describe(&self, now_ms: u64) -> String {
        let head = self.slots.iter().next().map(|(stream, slot)| format!("{stream}: {}", slot.describe(now_ms)));
        format!(
            "next frame {} {} pending {} head [{}] seen up to {} behind at {} ms",
            self.next_number,
            if self.intact { "intact" } else { "broken" },
            self.slots.len(),
            head.unwrap_or_default(),
            self.seen_end,
            self.timing.behind_ms,
        )
    }

    /// The transport reports a new stream. It reports them in order.
    pub fn on_stream(&mut self, now_ms: u64, stream: u64) {
        self.asked_ms.get_or_insert(now_ms);
        self.slots.entry(stream).or_insert_with(|| Slot::new(now_ms));
    }

    /// The next bytes of a stream.
    pub fn on_data(&mut self, now_ms: u64, stream: u64, data: &[u8]) {
        let Some(slot) = self.slots.get_mut(&stream) else { return };
        let Some(header) = slot.add(data) else { return };
        let info = header.info;
        self.seen_end = self.seen_end.max(info.number.saturating_add(1));
        self.baseline.note(now_ms, info.capture_us);
        // From before a pause, or built on frames that were given up: it can
        // never be shown.
        let on_shown_chain = self.intact && info.chain == self.chain;
        let orphan = info.kind == FrameKind::Delta && info.chain < self.next_number && !on_shown_chain;
        if orphan || info.number < self.next_number {
            self.slots.remove(&stream);
            self.stops.push(stream);
        }
    }

    /// A stream ended after its last byte.
    pub fn on_end(&mut self, stream: u64) {
        if let Some(slot) = self.slots.get_mut(&stream) {
            slot.end();
        }
    }

    /// The host abandoned a stream: its frame will never be whole.
    pub fn on_reset(&mut self, stream: u64) {
        if let Some(slot) = self.slots.get_mut(&stream) {
            slot.reset();
        }
    }

    /// Whether time alone can give `poll` something to do. While it cannot,
    /// `poll` need not be called before the next event.
    pub fn waiting(&self) -> bool {
        !self.slots.is_empty() || self.shown_late || (self.asked_ms.is_some() && !self.intact)
    }

    /// What to do now. Call after every event and, while `waiting`, every few
    /// milliseconds.
    pub fn poll(&mut self, now_ms: u64) -> Vec<Step> {
        self.poll_among(now_ms, None)
    }

    /// `poll` while some streams are not known to be ours or another view's;
    /// `unclaimed` is the oldest of them.
    pub(super) fn poll_among(&mut self, now_ms: u64, unclaimed: Option<u64>) -> Vec<Step> {
        self.unclaimed = unclaimed;
        let mut steps = Vec::new();
        let bytes: usize = self.slots.values().map(Slot::bytes).sum();
        if self.slots.len() > MAX_PENDING || bytes > MAX_PENDING_BYTES {
            let all = std::mem::take(&mut self.slots);
            self.stops.extend(all.iter().filter(|(_, slot)| slot.worth_stopping()).map(|(stream, _)| *stream));
            self.intact = false;
        }
        loop {
            while (self.skipping && self.show_restart(&mut steps))
                || self.show_next(now_ms, &mut steps)
                || self.show_restart(&mut steps)
            {}
            if !self.head_is_hopeless() {
                break;
            }
            self.break_chain();
        }
        self.ask_if_needed(now_ms, &mut steps);
        steps.extend(self.stops.drain(..).map(|stream| Step::Stop { stream }));
        steps
    }

    fn follows(&self, info: &FrameInfo) -> bool {
        self.intact && info.kind == FrameKind::Delta && info.number == self.next_number && info.chain == self.chain
    }

    /// Shows the oldest wanted frame if it is whole and follows the last one.
    fn show_next(&mut self, now_ms: u64, steps: &mut Vec<Step>) -> bool {
        let Some((stream, slot)) = self.slots.first_key_value() else { return false };
        let Some(info) = slot.header.filter(|_| slot.complete()).map(|header| header.info) else { return false };
        if !self.follows(&info) {
            return false;
        }
        let stream = *stream;
        let slot = self.slots.remove(&stream).expect("just found");
        self.shown_late |= self.baseline.lateness_ms(now_ms, info.capture_us) >= self.timing.behind_ms;
        self.next_number = info.number + 1;
        steps.push(Step::Frame(Frame { info, body: slot.into_body(), repaired: false }));
        true
    }

    /// Shows the newest whole key or recovery frame, whatever is still
    /// missing before it, and lets go of everything older.
    fn show_restart(&mut self, steps: &mut Vec<Step>) -> bool {
        let found = self.slots.iter().rev().find(|(_, slot)| slot.complete() && slot.restarts());
        let Some(stream) = found.map(|(stream, _)| *stream) else { return false };
        let mut kept = self.slots.split_off(&stream);
        let passed = std::mem::take(&mut self.slots);
        self.stops.extend(passed.iter().filter(|(_, slot)| slot.worth_stopping()).map(|(stream, _)| *stream));
        let slot = kept.remove(&stream).expect("just found");
        self.slots = kept;
        let info = slot.header.expect("a complete frame has a header").info;
        self.lost += info.number.saturating_sub(self.next_number);
        self.intact = true;
        self.chain = info.number;
        self.next_number = info.number + 1;
        self.shown_late = false;
        self.skipping = false;
        steps.push(Step::Frame(Frame { info, body: slot.into_body(), repaired: false }));
        true
    }
}

#[cfg(test)]
mod behind_tests;
#[cfg(test)]
mod tests;
