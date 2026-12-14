//! Bitrate, resolution and frame-rate controller.
//!
//! Pure logic: the caller passes the time in milliseconds and the congestion
//! signals, and gets back what the capture and encoder should run at. The
//! numbers are the starting values from `docs/screenshare-plan.md`.

mod ladder;

pub use ladder::{ceiling_rung, scaled_size, LADDER};
use macremote_proto::MaxRes;

pub const MIN_BITRATE: u32 = 1_000_000;
pub const MAX_BITRATE: u32 = 40_000_000;
/// High enough to start on the native rung; the first congestion signal
/// corrects it within a second if the path cannot carry it.
pub const START_BITRATE: u32 = 15_000_000;

/// Median frame delay above the viewer's own minimum that counts as congestion.
///
/// The median, not the p95 the plan started with: over a tunnel that resends
/// lost packets, single frames are 40-170 ms late all the time without any
/// queue building, while a queue shows as every frame being late.
const DELAY_LIMIT_MS: u32 = 50;
/// Video waiting unsent on the host that counts as congestion.
const BACKLOG_LIMIT_MS: u32 = 150;
const DECREASE: f64 = 0.8;
const INCREASE: f64 = 1.08;
/// Used instead of `INCREASE` close to the bitrate that last caused congestion.
const INCREASE_NEAR_KNEE: f64 = 1.02;
/// "Close" starts at this share of the knee; above `KNEE_PASSED` the knee is obsolete.
const KNEE_NEAR: f64 = 0.9;
const KNEE_PASSED: f64 = 1.1;
const KNEE_FORGET_MS: u64 = 60_000;
/// A decrease needs this long to show in the signals before the next one.
const DECREASE_HOLD_MS: u64 = 500;
/// The delay counts as falling when it is this much under the previous
/// reading. A slower fall than that is helped along by another decrease.
const FALLING_BY_MS: u32 = 10;
const QUIET_BEFORE_INCREASE_MS: u64 = 3_000;
const INCREASE_EVERY_MS: u64 = 1_000;
/// Above this bitrate a quiet path only counts as proof if the stream used
/// at least `USED_SHARE` of its target. Below it the target may rise on a
/// still screen, so that the picture gets its full size back after trouble.
const UNPROVEN_ABOVE: f64 = START_BITRATE as f64;
const USED_SHARE: f64 = 0.5;
const STEP_DOWN_AFTER_MS: u64 = 1_000;
const STEP_UP_AFTER_MS: u64 = 5_000;
const STEP_UP_MARGIN: f64 = 1.2;

/// What was observed since the last update.
#[derive(Debug, Clone, Copy, Default)]
pub struct Signals {
    /// Median frame delay from the viewer's latest `Feedback`; `None` when none
    /// arrived or it covered too few frames to mean anything.
    pub delay_p50_ms: Option<u32>,
    /// How long the oldest unsent frame has been waiting on the host.
    pub backlog_ms: u32,
    /// What the encoder produced over the last second; `None` if not measured.
    pub used_bps: Option<u32>,
}

/// What capture and encoder should run at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub bitrate_bps: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[derive(Debug)]
pub struct Controller {
    native: (u32, u32),
    bitrate: f64,
    rung: usize,
    /// Index of the best rung the viewer allows, and the setting behind it.
    ceiling: usize,
    ceiling_set: (MaxRes, u32),
    last_congestion_ms: u64,
    last_decrease_ms: Option<u64>,
    /// How bad the previous congested reading was; `None` after a calm one.
    last_level_ms: Option<u32>,
    last_increase_ms: u64,
    /// The bitrate that last led to congestion, and when.
    knee: Option<(f64, u64)>,
    below_since_ms: Option<u64>,
    above_since_ms: Option<u64>,
}

impl Controller {
    pub fn new(native: (u32, u32), now_ms: u64) -> Self {
        Self::with_bitrate(native, now_ms, START_BITRATE)
    }

    pub fn with_bitrate(native: (u32, u32), now_ms: u64, bitrate_bps: u32) -> Self {
        let mut c = Controller {
            native,
            bitrate: bitrate_bps.clamp(MIN_BITRATE, MAX_BITRATE) as f64,
            rung: 0,
            ceiling: 0,
            ceiling_set: (MaxRes::Auto, 0),
            last_congestion_ms: now_ms,
            last_decrease_ms: None,
            last_level_ms: None,
            last_increase_ms: now_ms,
            knee: None,
            below_since_ms: None,
            above_since_ms: None,
        };
        c.rung = c.best_rung_for_bitrate();
        c
    }

    pub fn target(&self) -> Target {
        let rung = LADDER[self.rung];
        let (width, height) = scaled_size(self.native, rung.height);
        Target { bitrate_bps: self.bitrate.round() as u32, width, height, fps: rung.fps }
    }

    /// The viewer changed its maximum resolution (or, for `Auto`, its window).
    /// Takes effect at once: the user asked for it.
    pub fn set_ceiling(&mut self, cap: MaxRes, view_height: u32) -> Target {
        self.ceiling_set = (cap, view_height);
        self.ceiling = ceiling_rung(self.native.1, cap, view_height);
        self.rung = self.best_rung_for_bitrate();
        self.below_since_ms = None;
        self.above_since_ms = None;
        self.target()
    }

    /// Another display, of another size, is shown from now on.
    pub fn set_native(&mut self, native: (u32, u32)) -> Target {
        self.native = native;
        let (cap, view_height) = self.ceiling_set;
        self.set_ceiling(cap, view_height)
    }

    /// Nothing was sent until now. That says nothing about the path, so the
    /// bitrate stays and has to be proven again before it rises.
    pub fn resume(&mut self, now_ms: u64) {
        self.last_congestion_ms = now_ms;
        self.last_increase_ms = now_ms;
        self.last_level_ms = None;
        self.below_since_ms = None;
        self.above_since_ms = None;
    }

    pub fn update(&mut self, now_ms: u64, signals: Signals) -> Target {
        let congested =
            signals.delay_p50_ms.is_some_and(|d| d > DELAY_LIMIT_MS) || signals.backlog_ms > BACKLOG_LIMIT_MS;
        if congested {
            self.last_congestion_ms = now_ms;
            // After a collapse the delay stays high for seconds while the
            // queue empties. That is the earlier decrease working, not a
            // reason for another: without this check 40 Mbps became 1.4 Mbps
            // in five seconds.
            let level = signals.delay_p50_ms.unwrap_or(0).max(signals.backlog_ms);
            let draining = self.last_level_ms.is_some_and(|before| level + FALLING_BY_MS <= before);
            self.last_level_ms = Some(level);
            let held = self.last_decrease_ms.is_some_and(|t| now_ms - t < DECREASE_HOLD_MS);
            if !held && !draining {
                self.knee = Some((self.bitrate, now_ms));
                self.bitrate = (self.bitrate * DECREASE).max(MIN_BITRATE as f64);
                self.last_decrease_ms = Some(now_ms);
            }
        } else if now_ms - self.last_congestion_ms >= QUIET_BEFORE_INCREASE_MS
            && now_ms - self.last_increase_ms >= INCREASE_EVERY_MS
            && self.proven_by(signals.used_bps)
        {
            self.bitrate = (self.bitrate * self.increase_factor(now_ms)).min(MAX_BITRATE as f64);
            self.last_increase_ms = now_ms;
        }
        if !congested {
            self.last_level_ms = None;
        }
        self.step_rung(now_ms);
        self.target()
    }

    /// A still screen needs a fraction of the target, and nothing goes wrong
    /// at any target while it is still. Raising the target then says nothing
    /// about the path, and the next full-screen change would be encoded at a
    /// rate nobody has tried: seen as 40 Mbps targets over 1-5 Mbps of video,
    /// with 50-100 ms of delay at the next change.
    fn proven_by(&self, used_bps: Option<u32>) -> bool {
        self.bitrate < UNPROVEN_ABOVE || used_bps.is_none_or(|used| used as f64 >= USED_SHARE * self.bitrate)
    }

    /// Probes slowly near the bitrate that last caused congestion, so the
    /// stream sits just under the path's limit instead of bouncing off it.
    fn increase_factor(&mut self, now_ms: u64) -> f64 {
        let Some((knee, since)) = self.knee else { return INCREASE };
        if now_ms - since >= KNEE_FORGET_MS || self.bitrate > knee * KNEE_PASSED {
            self.knee = None;
            INCREASE
        } else if self.bitrate * INCREASE > knee * KNEE_NEAR {
            INCREASE_NEAR_KNEE
        } else {
            INCREASE
        }
    }

    fn step_rung(&mut self, now_ms: u64) {
        let last = LADDER.len() - 1;
        if self.rung < last && self.bitrate < LADDER[self.rung].min_bitrate as f64 {
            let since = *self.below_since_ms.get_or_insert(now_ms);
            if now_ms - since >= STEP_DOWN_AFTER_MS {
                self.rung += 1;
                self.below_since_ms = None;
                self.above_since_ms = None;
            }
        } else {
            self.below_since_ms = None;
        }
        let can_rise =
            self.rung > self.ceiling && self.bitrate >= LADDER[self.rung - 1].min_bitrate as f64 * STEP_UP_MARGIN;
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

    /// The best allowed rung whose lowest bitrate the current bitrate reaches.
    fn best_rung_for_bitrate(&self) -> usize {
        (self.ceiling..LADDER.len()).find(|&i| self.bitrate >= LADDER[i].min_bitrate as f64).unwrap_or(LADDER.len() - 1)
    }
}

#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod tests;
