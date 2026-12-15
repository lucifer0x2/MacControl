//! The picture size and frame rate of one view, from the bitrate it has and
//! the maximum its viewer allows.

use super::ladder::{ceiling_rung, scaled_size, LADDER};
use macremote_proto::MaxRes;

const STEP_DOWN_AFTER_MS: u64 = 1_000;
const STEP_UP_AFTER_MS: u64 = 5_000;
const STEP_UP_MARGIN: f64 = 1.2;
/// A view that gets another share of the bitrate keeps its size for this long.
/// Every size costs a key frame, and the focus may be on its way back already.
const SHARE_SETTLES_MS: u64 = 1_000;

#[derive(Debug)]
pub struct Shape {
    native: (u32, u32),
    rung: usize,
    /// Index of the best rung the viewer allows, and the setting behind it.
    ceiling: usize,
    ceiling_set: (MaxRes, u32),
    below_since_ms: Option<u64>,
    above_since_ms: Option<u64>,
    /// When to go by the new share, without the steps in between.
    settles_at_ms: Option<u64>,
}

impl Shape {
    pub fn new(native: (u32, u32), bitrate: f64) -> Shape {
        let mut shape = Shape {
            native,
            rung: 0,
            ceiling: 0,
            ceiling_set: (MaxRes::Auto, 0),
            below_since_ms: None,
            above_since_ms: None,
            settles_at_ms: None,
        };
        shape.rung = shape.best_rung(bitrate);
        shape
    }

    /// Width, height and frames per second.
    pub fn size(&self) -> (u32, u32, u32) {
        let rung = LADDER[self.rung];
        let (width, height) = scaled_size(self.native, rung.height);
        (width, height, rung.fps)
    }

    /// The viewer changed its maximum resolution (or, for `Auto`, its window).
    /// Takes effect at once: the user asked for it.
    pub fn set_ceiling(&mut self, cap: MaxRes, view_height: u32, bitrate: f64) {
        self.ceiling_set = (cap, view_height);
        self.ceiling = ceiling_rung(self.native.1, cap, view_height);
        self.take_best(bitrate);
    }

    /// The source has another size from now on.
    pub fn set_native(&mut self, native: (u32, u32), bitrate: f64) {
        self.native = native;
        let (cap, view_height) = self.ceiling_set;
        self.set_ceiling(cap, view_height, bitrate);
    }

    /// The view's share is another one from now on, whatever the path does.
    pub fn new_share(&mut self, now_ms: u64) {
        self.settles_at_ms = Some(now_ms + SHARE_SETTLES_MS);
    }

    pub fn forget_waits(&mut self) {
        self.below_since_ms = None;
        self.above_since_ms = None;
    }

    /// Goes by a new share once it has settled. Returns whether it still has to.
    pub fn settle(&mut self, now_ms: u64, bitrate: f64) -> bool {
        match self.settles_at_ms {
            Some(at) if now_ms < at => true,
            Some(_) => {
                self.take_best(bitrate);
                false
            }
            None => false,
        }
    }

    /// One rung at a time, and only after the bitrate has been beyond the
    /// present one for a while.
    pub fn step(&mut self, now_ms: u64, bitrate: f64) {
        if self.settle(now_ms, bitrate) {
            return;
        }
        let last = LADDER.len() - 1;
        if self.rung < last && bitrate < LADDER[self.rung].min_bitrate as f64 {
            let since = *self.below_since_ms.get_or_insert(now_ms);
            if now_ms - since >= STEP_DOWN_AFTER_MS {
                self.rung += 1;
                self.forget_waits();
            }
        } else {
            self.below_since_ms = None;
        }
        let can_rise = self.rung > self.ceiling && bitrate >= LADDER[self.rung - 1].min_bitrate as f64 * STEP_UP_MARGIN;
        if can_rise {
            let since = *self.above_since_ms.get_or_insert(now_ms);
            if now_ms - since >= STEP_UP_AFTER_MS {
                self.rung -= 1;
                self.above_since_ms = None;
            }
        } else {
            self.above_since_ms = None;
        }
        self.rung = self.rung.max(self.ceiling);
    }

    fn take_best(&mut self, bitrate: f64) {
        self.rung = self.best_rung(bitrate);
        self.settles_at_ms = None;
        self.forget_waits();
    }

    /// The best allowed rung whose lowest bitrate the current bitrate reaches.
    fn best_rung(&self, bitrate: f64) -> usize {
        (self.ceiling..LADDER.len()).find(|&i| bitrate >= LADDER[i].min_bitrate as f64).unwrap_or(LADDER.len() - 1)
    }
}
