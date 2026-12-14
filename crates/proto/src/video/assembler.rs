//! The viewer's side of video as datagrams: puts fragments back together,
//! asks for missing ones again, hands frames out in an order the decoder can
//! take, and when a frame cannot be completed in time gives it up and asks
//! for a frame that does not build on it.
//!
//! Pure logic: the caller passes the time and carries the events out.

mod partial;
mod timing;

use super::fragment::{Fragment, FrameInfo, FrameKind};
use partial::Partial;
use std::collections::BTreeMap;
pub use timing::Timing;

/// More frames than this in the air at once means something is wrong.
const MAX_PENDING: usize = 256;
const MAX_PENDING_BYTES: usize = 48 * 1024 * 1024;
/// This many frames in a row lost whole are not asked for again: showing
/// them late, one after the other, is worse than skipping to a new picture.
const MAX_UNSEEN_RUN: usize = 3;
/// Frames asked for again in one round, so a bad moment cannot flood the host.
const MAX_REQUESTS_PER_POLL: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub info: FrameInfo,
    pub body: Vec<u8>,
    /// Fragments had to be sent again to complete it.
    pub repaired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The next frame for the decoder.
    Frame(Frame),
    /// Send `Message::Resend`.
    Resend { frame: u32, fragments: Vec<u16> },
    /// Send `Message::Recover`.
    Recover { from: u32 },
}

pub struct Assembler {
    timing: Timing,
    /// The lowest frame number still of interest.
    floor: u32,
    /// The frame before `floor` went to the decoder, so `floor` can follow it.
    intact: bool,
    /// The chain the frames given to the decoder belong to.
    chain: u32,
    pending: BTreeMap<u32, Partial>,
    /// One past the highest frame number any fragment has shown.
    seen_end: u32,
    /// When a recovery was last asked for, or the wait for a first frame began.
    recover_clock_ms: Option<u64>,
    lost: u32,
    repaired: u32,
}

impl Assembler {
    pub fn new(timing: Timing) -> Assembler {
        Assembler {
            timing,
            floor: 0,
            intact: false,
            chain: 0,
            pending: BTreeMap::new(),
            seen_end: 0,
            recover_clock_ms: None,
            lost: 0,
            repaired: 0,
        }
    }

    /// A new one that takes the frames numbered `first` and above: those below
    /// are from before a pause, and neither shown nor missed.
    pub fn starting_at(self, first: u32) -> Assembler {
        Assembler { floor: first, seen_end: first, ..self }
    }

    /// The path's round-trip time is known, or has changed.
    pub fn set_round_trip(&mut self, round_trip_ms: u64) {
        self.timing = Timing::for_round_trip(round_trip_ms);
    }

    /// For traces: where the assembler stands.
    pub fn describe(&self, now_ms: u64) -> String {
        let head =
            self.pending.iter().next().map(|(number, partial)| format!("{number}: {}", partial.describe(now_ms)));
        format!(
            "next {} {} pending {} head [{}] seen up to {} repeat {} ms",
            self.floor,
            if self.intact { "intact" } else { "broken" },
            self.pending.len(),
            head.unwrap_or_default(),
            self.seen_end,
            self.timing.resend_repeat_ms,
        )
    }

    /// Frames passed over and frames completed by resending, since the last call.
    pub fn take_counts(&mut self) -> (u32, u32) {
        (std::mem::take(&mut self.lost), std::mem::take(&mut self.repaired))
    }

    pub fn on_fragment(&mut self, now_ms: u64, fragment: &Fragment<'_>) {
        let info = fragment.info;
        self.seen_end = self.seen_end.max(info.number.saturating_add(1));
        if info.number < self.floor {
            return;
        }
        if info.kind == FrameKind::Delta {
            if info.chain >= self.floor {
                // Its chain starts at a frame that is still to come: chase that one.
                self.pending.entry(info.chain).or_insert_with(|| Partial::unknown(now_ms));
            } else if !(self.intact && info.chain == self.chain) {
                return; // built on frames that were given up
            }
        }
        if !self.pending.contains_key(&info.number) && self.pending.len() >= MAX_PENDING {
            return;
        }
        self.pending.entry(info.number).or_insert_with(|| Partial::unknown(now_ms)).add(now_ms, fragment);
    }

    /// Whether time alone can give `poll` something to do. While it cannot,
    /// `poll` need not be called before the next fragment.
    pub fn waiting(&self) -> bool {
        !self.intact || !self.pending.is_empty()
    }

    /// What to do now. Call after every fragment and, while `waiting`, every
    /// few milliseconds.
    pub fn poll(&mut self, now_ms: u64) -> Vec<Event> {
        let mut events = Vec::new();
        self.recover_clock_ms.get_or_insert(now_ms);
        self.deliver(&mut events);
        self.note_gaps(now_ms);
        while self.give_up_if_late(now_ms, &mut events) {
            self.deliver(&mut events);
        }
        self.request_resends(now_ms, &mut events);
        let waited = now_ms.saturating_sub(self.recover_clock_ms.unwrap_or(now_ms));
        if !self.intact && self.pending.is_empty() && waited >= self.timing.recover_repeat_ms {
            self.ask_to_recover(now_ms, &mut events);
        }
        events
    }

    fn deliver(&mut self, events: &mut Vec<Event>) {
        loop {
            // A complete key or recovery frame is shown at once, whatever is
            // still missing before it.
            let restart = self.pending.iter().rev().find(|(_, p)| p.complete() && p.restarts()).map(|(n, _)| *n);
            let next = restart.or_else(|| {
                (self.intact && self.pending.get(&self.floor).is_some_and(Partial::complete)).then_some(self.floor)
            });
            let Some(number) = next else { return };
            let partial = self.pending.remove(&number).expect("just found");
            let repaired = partial.repaired;
            let Some((info, body)) = partial.into_frame() else { return };
            self.lost += number - self.floor;
            self.repaired += repaired as u32;
            self.floor = number + 1;
            self.intact = true;
            if info.kind != FrameKind::Delta {
                self.chain = number;
            }
            self.pending = self.pending.split_off(&self.floor);
            events.push(Event::Frame(Frame { info, body, repaired }));
        }
    }

    /// A frame number between wanted frames that nothing has arrived of is a
    /// frame that was lost whole. Note it, so that it is asked for.
    fn note_gaps(&mut self, now_ms: u64) {
        let Some(last) = self.pending.keys().next_back().copied() else { return };
        let first = if self.intact { self.floor } else { *self.pending.keys().next().expect("not empty") };
        if (last - first) as usize >= MAX_PENDING {
            return;
        }
        for number in first..last {
            self.pending.entry(number).or_insert_with(|| Partial::unknown(now_ms));
        }
    }

    /// Gives up the oldest wanted frame when it is overdue or one of a run of
    /// frames lost whole, and with it every frame built on it. Returns
    /// whether it did.
    fn give_up_if_late(&mut self, now_ms: u64, events: &mut Vec<Event>) -> bool {
        let bytes: usize = self.pending.values().map(Partial::bytes).sum();
        let overflow = self.pending.len() >= MAX_PENDING || bytes > MAX_PENDING_BYTES;
        let Some((head, partial)) = self.pending.iter().next() else { return false };
        let late = partial.overdue(now_ms, &self.timing);
        let unseen_run = self.pending.values().take_while(|p| p.info().is_none()).count() >= MAX_UNSEEN_RUN;
        if partial.complete() || !(late || overflow || unseen_run) {
            return false;
        }
        // What survives: the next frame that starts a chain, and what follows
        // it. A frame nothing has arrived of starts a chain if a later frame
        // names it as its chain start.
        let head = *head;
        let named: Vec<u32> = self.pending.values().filter_map(|p| p.info().map(|info| info.chain)).collect();
        let restart = self
            .pending
            .iter()
            .find(|(number, p)| **number > head && !overflow && (p.restarts() || named.contains(number)))
            .map(|(number, _)| *number);
        let new_floor = restart.unwrap_or(self.seen_end.max(head + 1));
        self.lost += new_floor - self.floor;
        self.floor = new_floor;
        self.intact = false;
        self.pending = self.pending.split_off(&new_floor);
        if restart.is_none() {
            self.ask_to_recover(now_ms, events);
        }
        true
    }

    fn ask_to_recover(&mut self, now_ms: u64, events: &mut Vec<Event>) {
        self.recover_clock_ms = Some(now_ms);
        events.push(Event::Recover { from: self.floor });
    }

    fn request_resends(&mut self, now_ms: u64, events: &mut Vec<Event>) {
        let seen_end = self.seen_end;
        let mut requests = 0;
        for (number, partial) in self.pending.iter_mut() {
            if partial.complete() || requests == MAX_REQUESTS_PER_POLL {
                continue;
            }
            if let Some(fragments) = partial.next_request(now_ms, seen_end > number + 1, &self.timing) {
                events.push(Event::Resend { frame: *number, fragments });
                requests += 1;
            }
        }
    }
}

#[cfg(test)]
mod giving_up_tests;
#[cfg(test)]
mod tests;
