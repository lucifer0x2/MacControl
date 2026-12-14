//! Frame delay measurement for the feedback messages and the status text.
//!
//! The host stamps each frame with its own clock. The two clocks are not
//! synchronised, so `arrival - capture` is only meaningful relative to the
//! lowest value seen recently: the excess over that minimum is the delay.

mod summary;

use macremote_proto::Feedback;
pub use summary::Summary;

/// The minimum is forgotten after one to two of these, so that slow clock
/// drift between the machines cannot build up into a false delay.
const MIN_WINDOW_US: u64 = 15_000_000;

#[derive(Debug, Default)]
pub struct DelayTracker {
    min_now: Option<i64>,
    min_before: Option<i64>,
    window_started_us: u64,
    delays_ms: Vec<u16>,
    bytes: u32,
    lost: u32,
    repaired: u32,
    summary: Summary,
}

impl DelayTracker {
    /// The whole session so far.
    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    pub fn on_frame(&mut self, capture_us: u64, arrival_us: u64, bytes: usize) {
        if arrival_us.saturating_sub(self.window_started_us) >= MIN_WINDOW_US {
            self.min_before = self.min_now.take();
            self.window_started_us = arrival_us;
        }
        let offset = arrival_us as i64 - capture_us as i64;
        self.min_now = Some(self.min_now.map_or(offset, |m| m.min(offset)));
        let floor = self.min_before.map_or(offset, |m| m.min(offset)).min(self.min_now.unwrap_or(offset));
        let excess_ms = ((offset - floor) / 1000).clamp(0, u16::MAX as i64) as u16;
        self.delays_ms.push(excess_ms);
        self.summary.on_frame(excess_ms, arrival_us / 1000);
        self.bytes = self.bytes.saturating_add(bytes as u32);
    }

    /// The next frame is compared with those after it, not with earlier ones:
    /// the clocks may have drifted apart during a long pause.
    pub fn start_afresh(&mut self) {
        *self = DelayTracker { summary: std::mem::take(&mut self.summary), ..DelayTracker::default() };
        self.summary.pause();
    }

    /// Frames that could not be shown, and frames shown only after fragments
    /// were sent again.
    pub fn on_losses(&mut self, lost: u32, repaired: u32) {
        self.lost = self.lost.saturating_add(lost);
        self.repaired = self.repaired.saturating_add(repaired);
        self.summary.on_losses(lost, repaired);
    }

    /// Summarises the frames since the last call and starts a new interval.
    pub fn take_feedback(&mut self) -> Feedback {
        let mut delays = std::mem::take(&mut self.delays_ms);
        delays.sort_unstable();
        let at = |q: f64| -> u16 {
            let last = delays.len().saturating_sub(1);
            delays.get(((last as f64) * q).ceil() as usize).copied().unwrap_or(0)
        };
        Feedback {
            frames: delays.len().min(u16::MAX as usize) as u16,
            delay_p50_ms: at(0.5),
            delay_p95_ms: at(0.95),
            delay_max_ms: delays.last().copied().unwrap_or(0),
            bytes: std::mem::take(&mut self.bytes),
            lost: std::mem::take(&mut self.lost).min(u16::MAX as u32) as u16,
            repaired: std::mem::take(&mut self.repaired).min(u16::MAX as u32) as u16,
        }
    }
}

/// Frame rate and bitrate over the last few feedback intervals.
#[derive(Debug, Default)]
pub struct Rates {
    /// Frames, bytes, p95 delay and frames lost of each interval.
    recent: std::collections::VecDeque<(u16, u32, u16, u16)>,
}

impl Rates {
    const INTERVALS: usize = 4;

    pub fn push(&mut self, feedback: &Feedback) {
        self.recent.push_back((feedback.frames, feedback.bytes, feedback.delay_p95_ms, feedback.lost));
        while self.recent.len() > Self::INTERVALS {
            self.recent.pop_front();
        }
    }

    /// `(frames per second, megabits per second, worst p95 delay in ms)`,
    /// given how long one interval lasts.
    pub fn summary(&self, interval_secs: f64) -> (f64, f64, u16) {
        let secs = (self.recent.len() as f64 * interval_secs).max(interval_secs);
        let frames: u32 = self.recent.iter().map(|r| r.0 as u32).sum();
        let bytes: u64 = self.recent.iter().map(|r| r.1 as u64).sum();
        let delay = self.recent.iter().filter(|r| r.0 > 0).map(|r| r.2).max().unwrap_or(0);
        (frames as f64 / secs, bytes as f64 * 8.0 / secs / 1e6, delay)
    }

    /// Frames that could not be shown over the same intervals.
    pub fn lost(&self) -> u32 {
        self.recent.iter().map(|r| r.3 as u32).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delay_is_the_excess_over_the_lowest_offset() {
        let mut t = DelayTracker::default();
        // The host clock is 5 s behind; the path adds 20 ms at best.
        let offset = 5_000_000 + 20_000;
        t.on_frame(1_000_000, 1_000_000 + offset, 1000);
        t.on_frame(1_016_000, 1_016_000 + offset + 30_000, 500);
        t.on_frame(1_033_000, 1_033_000 + offset + 4_000, 500);
        let fb = t.take_feedback();
        assert_eq!((fb.frames, fb.bytes), (3, 2000));
        assert_eq!((fb.delay_p50_ms, fb.delay_p95_ms, fb.delay_max_ms), (4, 30, 30));
    }

    #[test]
    fn losses_are_reported_once() {
        let mut t = DelayTracker::default();
        t.on_losses(2, 1);
        t.on_losses(1, 0);
        let fb = t.take_feedback();
        assert_eq!((fb.lost, fb.repaired, fb.frames), (3, 1, 0));
        assert_eq!(t.take_feedback(), Feedback::default());
    }

    #[test]
    fn a_host_clock_ahead_of_ours_works_too() {
        let mut t = DelayTracker::default();
        t.on_frame(9_000_000, 1_000, 1);
        t.on_frame(9_100_000, 151_000, 1);
        assert_eq!(t.take_feedback().delay_max_ms, 50);
    }

    #[test]
    fn an_interval_without_frames_reports_zeroes() {
        let mut t = DelayTracker::default();
        assert_eq!(t.take_feedback(), Feedback::default());
        t.on_frame(0, 10, 7);
        t.take_feedback();
        assert_eq!(t.take_feedback(), Feedback::default());
    }

    #[test]
    fn the_minimum_is_forgotten_so_drift_does_not_look_like_delay() {
        let mut t = DelayTracker::default();
        t.on_frame(0, 1_000, 1);
        // 40 s later the clocks have drifted 60 ms apart; nothing is late.
        let mut now = 0;
        while now < 40_000_000 {
            now += 500_000;
            t.on_frame(now, now + 61_000, 1);
        }
        t.take_feedback();
        t.on_frame(now + 1, now + 1 + 61_000, 1);
        assert_eq!(t.take_feedback().delay_max_ms, 0);
    }

    #[test]
    fn after_a_pause_delays_are_measured_anew_and_the_pause_is_no_stall() {
        let mut t = DelayTracker::default();
        t.on_frame(0, 1_000, 1);
        t.on_losses(1, 0);
        t.start_afresh();
        // Two seconds later, and the clocks are 300 ms further apart.
        t.on_frame(2_000_000, 2_301_000, 1);
        assert_eq!(t.take_feedback(), Feedback { frames: 1, bytes: 1, ..Feedback::default() });
        let summary = t.summary().to_string();
        assert!(summary.starts_with("2 frames:") && summary.contains("| 0 pauses"), "{summary}");
    }

    #[test]
    fn rates_average_the_last_intervals() {
        let mut r = Rates::default();
        assert_eq!(r.summary(0.25), (0.0, 0.0, 0));
        for _ in 0..6 {
            r.push(&Feedback { frames: 15, bytes: 250_000, delay_p95_ms: 9, ..Default::default() });
        }
        r.push(&Feedback { frames: 0, bytes: 0, delay_p95_ms: 0, lost: 2, ..Default::default() });
        let (fps, mbps, delay) = r.summary(0.25);
        assert_eq!((fps, delay, r.lost()), (45.0, 9, 2));
        assert!((mbps - 6.0).abs() < 1e-9);
    }
}
