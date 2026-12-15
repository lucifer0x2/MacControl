//! When the frames on their way cannot be shown as they are: a broken chain
//! is let go, and the host is asked for a recovery frame or to skip ahead.

use super::slot::Slot;
use super::{Sequencer, Step};
use crate::video::{FrameInfo, FrameKind};

impl Sequencer {
    /// The oldest wanted frame can never be shown: its stream was abandoned,
    /// or it is a delta frame that does not follow what was shown, nor what
    /// an older stream may still turn out to bring.
    pub(super) fn head_is_hopeless(&self) -> bool {
        let Some((stream, head)) = self.slots.first_key_value() else { return false };
        let may_be_preceded = self.unclaimed.is_some_and(|unclaimed| unclaimed < *stream);
        let orphan = |info: &FrameInfo| info.kind == FrameKind::Delta && !self.follows(info) && !may_be_preceded;
        head.dead || head.header.is_some_and(|header| orphan(&header.info))
    }

    /// Lets go of every frame that cannot be shown any more. What stays: from
    /// the first key or recovery frame known to be coming, or, when none is,
    /// the streams that may still turn out to be one and what builds on them.
    pub(super) fn break_chain(&mut self) {
        self.intact = false;
        let restart = self.slots.iter().find(|(_, slot)| slot.restarts()).map(|(stream, _)| *stream);
        let (next_number, unclaimed) = (self.next_number, self.unclaimed);
        let mut may_start_a_chain = false;
        let stops = &mut self.stops;
        self.slots.retain(|stream, slot| {
            may_start_a_chain |= unclaimed.is_some_and(|unclaimed| unclaimed < *stream);
            let keep = !slot.dead
                && restart.is_none_or(|restart| *stream >= restart)
                && match slot.header {
                    Some(h) if h.info.kind == FrameKind::Delta => may_start_a_chain && h.info.chain >= next_number,
                    _ => true,
                };
            may_start_a_chain |= keep;
            if !keep && slot.worth_stopping() {
                stops.push(*stream);
            }
            keep
        });
    }

    /// Asks for a recovery frame when the picture is broken and none is known
    /// to be coming, or when it is too far behind.
    pub(super) fn ask_if_needed(&mut self, now_ms: u64, steps: &mut Vec<Step>) {
        let head_restarts = self.slots.values().next().is_some_and(Slot::restarts);
        let restart_coming = self.slots.values().any(Slot::restarts);
        let behind = self.intact && !head_restarts && (self.shown_late || self.pending_is_late(now_ms));
        if behind && restart_coming {
            // What it waits for is older than a frame that needs none of it.
            self.break_chain();
            return;
        }
        if restart_coming || !(behind || !self.intact) {
            return;
        }
        // Before the first stream there is nothing to ask for: the host may
        // send its video another way, and would answer as if this was about it.
        let Some(asked_ms) = self.asked_ms else { return };
        if now_ms.saturating_sub(asked_ms) < self.timing.recover_repeat_ms {
            return;
        }
        self.asked_ms = Some(now_ms);
        self.skipping = behind;
        self.shown_late = false;
        steps.push(Step::Recover { from: self.seen_end });
    }

    /// The oldest wanted frame is overdue. Without its header its capture
    /// time is not known, but it is older than the frames after it.
    pub(super) fn pending_is_late(&self, now_ms: u64) -> bool {
        let Some(head) = self.slots.values().next() else { return false };
        let lateness = match self.slots.values().find_map(|slot| slot.header) {
            Some(header) => self.baseline.lateness_ms(now_ms, header.info.capture_us),
            None => now_ms.saturating_sub(head.opened_ms),
        };
        lateness >= self.timing.behind_ms
    }
}
