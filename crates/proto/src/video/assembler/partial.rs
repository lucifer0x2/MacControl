//! One frame on its way in: which fragments are there, which were asked for
//! again and when.

use super::Timing;
use crate::video::fragment::{Fragment, FrameInfo, FrameKind};

struct Known {
    info: FrameInfo,
    parts: Vec<Option<Vec<u8>>>,
    /// When each fragment was last asked for again.
    asked_ms: Vec<Option<u64>>,
    have: usize,
    /// One past the highest fragment index that has arrived.
    reached: usize,
}

pub(super) struct Partial {
    /// When the viewer first learned that this frame exists.
    first_seen_ms: u64,
    last_progress_ms: u64,
    /// `None` while no fragment of the frame has arrived: its existence is
    /// only known from the frames around it.
    known: Option<Known>,
    whole_asked_ms: Option<u64>,
    /// Fragments were asked for again at least once.
    pub repaired: bool,
}

impl Partial {
    pub fn unknown(now_ms: u64) -> Partial {
        Partial { first_seen_ms: now_ms, last_progress_ms: now_ms, known: None, whole_asked_ms: None, repaired: false }
    }

    pub fn info(&self) -> Option<&FrameInfo> {
        self.known.as_ref().map(|known| &known.info)
    }

    /// A key or recovery frame: one that can be shown whatever came before.
    pub fn restarts(&self) -> bool {
        self.info().is_some_and(|info| info.kind != FrameKind::Delta)
    }

    pub fn complete(&self) -> bool {
        self.known.as_ref().is_some_and(|known| known.have == known.parts.len())
    }

    /// Nothing of it has arrived for too long, or it is too old to be worth
    /// completing.
    pub fn overdue(&self, now_ms: u64, timing: &Timing) -> bool {
        now_ms.saturating_sub(self.last_progress_ms) >= timing.stall_ms
            || now_ms.saturating_sub(self.first_seen_ms) >= timing.give_up_ms
    }

    pub fn bytes(&self) -> usize {
        self.known.as_ref().map_or(0, |known| known.parts.iter().flatten().map(Vec::len).sum())
    }

    pub fn add(&mut self, now_ms: u64, fragment: &Fragment<'_>) {
        let whole_asked_ms = self.whole_asked_ms;
        let known = self.known.get_or_insert_with(|| Known {
            info: fragment.info,
            parts: vec![None; fragment.count as usize],
            // What was asked for as a whole need not be asked for piece by piece at once.
            asked_ms: vec![whole_asked_ms; fragment.count as usize],
            have: 0,
            reached: 0,
        });
        let index = fragment.index as usize;
        if known.info != fragment.info || known.parts.len() != fragment.count as usize || known.parts[index].is_some() {
            return;
        }
        known.parts[index] = Some(fragment.payload.to_vec());
        known.have += 1;
        known.reached = known.reached.max(index + 1);
        self.last_progress_ms = now_ms;
    }

    /// The fragments to ask for again now; `Some(vec![])` asks for the whole
    /// frame. `later_seen`: a frame after this one has started to arrive, so
    /// nothing more of this one is on its way for the first time.
    pub fn next_request(&mut self, now_ms: u64, later_seen: bool, timing: &Timing) -> Option<Vec<u16>> {
        let due = |asked: Option<u64>| asked.is_none_or(|at| now_ms.saturating_sub(at) >= timing.resend_repeat_ms);
        let quiet = now_ms.saturating_sub(self.last_progress_ms) >= timing.tail_wait_ms;
        let Some(known) = self.known.as_mut() else {
            if !due(self.whole_asked_ms) || !(later_seen || quiet) {
                return None;
            }
            self.whole_asked_ms = Some(now_ms);
            self.repaired = true;
            return Some(Vec::new());
        };
        // Fragments arrive in order, so a hole below the highest one is a
        // loss; the end of the frame is one only once nothing more can come.
        let lost_below = if later_seen || quiet { known.parts.len() } else { known.reached };
        let wanted: Vec<u16> = (0..lost_below)
            .filter(|index| known.parts[*index].is_none() && due(known.asked_ms[*index]))
            .map(|index| index as u16)
            .collect();
        if wanted.is_empty() {
            return None;
        }
        wanted.iter().for_each(|index| known.asked_ms[*index as usize] = Some(now_ms));
        self.repaired = true;
        Some(wanted)
    }

    /// For traces: fragments there of how many, age and time without progress.
    pub fn describe(&self, now_ms: u64) -> String {
        let (age, idle) = (now_ms.saturating_sub(self.first_seen_ms), now_ms.saturating_sub(self.last_progress_ms));
        match &self.known {
            Some(known) => format!("{}/{} {:?} age {age} idle {idle}", known.have, known.parts.len(), known.info.kind),
            None => format!("unseen age {age} idle {idle}"),
        }
    }

    /// The frame's bytes. Only for a complete frame.
    pub fn into_frame(self) -> Option<(FrameInfo, Vec<u8>)> {
        let known = self.known?;
        let mut body = Vec::with_capacity(known.parts.iter().flatten().map(Vec::len).sum());
        for part in known.parts {
            body.extend(part?);
        }
        Some((known.info, body))
    }
}
