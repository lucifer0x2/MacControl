//! The budget as a session with a single picture uses it, which has to behave
//! like the controller there was before there were views.

use super::{Budget, Signals, Target, START_BITRATE};
use macremote_proto::MaxRes;

pub struct Controller(Budget);

const VIEW: u16 = 0;

impl Controller {
    pub fn new(native: (u32, u32), now_ms: u64) -> Controller {
        Controller::with_bitrate(native, now_ms, START_BITRATE)
    }

    pub fn with_bitrate(native: (u32, u32), now_ms: u64, bitrate_bps: u32) -> Controller {
        let mut budget = Budget::starting_at(now_ms, bitrate_bps);
        budget.add(now_ms, VIEW, native);
        Controller(budget)
    }

    pub fn target(&self) -> Target {
        self.0.target(VIEW).unwrap()
    }

    pub fn set_ceiling(&mut self, cap: MaxRes, view_height: u32) -> Target {
        self.0.set_ceiling(VIEW, cap, view_height);
        self.target()
    }

    pub fn set_native(&mut self, native: (u32, u32)) -> Target {
        self.0.set_native(VIEW, native);
        self.target()
    }

    pub fn resume(&mut self, now_ms: u64) {
        self.0.resume(now_ms);
    }

    pub fn update(&mut self, now_ms: u64, signals: Signals) -> Target {
        let used_bps = self.0.proof(&[(VIEW, signals.used_bps)]);
        assert_eq!(used_bps, signals.used_bps, "one view is all there is");
        self.0.update(now_ms, Signals { used_bps, ..signals });
        self.target()
    }
}
