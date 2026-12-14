//! How late a frame is, without a shared clock.
//!
//! The host stamps frames with its own clock, so `arrival - capture` only
//! means something against the lowest value seen recently: the excess over
//! that is how late the frame is. The lowest value is forgotten after one to
//! two windows, so that slow drift between the clocks cannot build up.

const WINDOW_MS: u64 = 15_000;

#[derive(Debug, Default)]
pub(super) struct Baseline {
    low_now: Option<i64>,
    low_before: Option<i64>,
    window_started_ms: u64,
}

impl Baseline {
    /// A frame captured at `capture_us` started to arrive at `now_ms`.
    pub fn note(&mut self, now_ms: u64, capture_us: u64) {
        if now_ms.saturating_sub(self.window_started_ms) >= WINDOW_MS {
            self.low_before = self.low_now.take();
            self.window_started_ms = now_ms;
        }
        let offset = now_ms as i64 - (capture_us / 1000) as i64;
        self.low_now = Some(self.low_now.map_or(offset, |low| low.min(offset)));
    }

    /// How much later than the quickest recent frame this one is at `now_ms`.
    /// Zero while nothing has been noted.
    pub fn lateness_ms(&self, now_ms: u64, capture_us: u64) -> u64 {
        let low = match (self.low_now, self.low_before) {
            (Some(now), Some(before)) => now.min(before),
            (Some(low), None) | (None, Some(low)) => low,
            (None, None) => return 0,
        };
        (now_ms as i64 - (capture_us / 1000) as i64 - low).max(0) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lateness_is_the_excess_over_the_quickest_frame() {
        let mut baseline = Baseline::default();
        assert_eq!(baseline.lateness_ms(500, 0), 0, "nothing to compare with yet");
        // The host's clock is 1000 ms ahead; the quickest frame takes 10 ms.
        baseline.note(40, 1_030_000);
        baseline.note(53, 1_063_000);
        assert_eq!(baseline.lateness_ms(53, 1_063_000), 0);
        assert_eq!(baseline.lateness_ms(140, 1_096_000), 54);
        assert_eq!(baseline.lateness_ms(10, 1_096_000), 0, "never negative");
    }

    #[test]
    fn an_old_low_is_forgotten_after_two_windows() {
        let mut baseline = Baseline::default();
        baseline.note(0, 0);
        // The clocks drift apart: from now on the offset is 50 ms.
        baseline.note(16_000, 15_950_000);
        assert_eq!(baseline.lateness_ms(16_000, 15_950_000), 50, "the old low still counts");
        baseline.note(31_000, 30_950_000);
        assert_eq!(baseline.lateness_ms(31_000, 30_950_000), 0);
    }
}
