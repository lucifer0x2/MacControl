//! How much the encoder produced over the last second, from its running byte
//! count. A second, because single frames vary too much to compare with a
//! bitrate target.

use std::collections::VecDeque;

const WINDOW_MS: u64 = 1_000;
/// Until the readings span this much there is no figure.
const MIN_SPAN_MS: u64 = 750;

#[derive(Default)]
pub struct Usage {
    /// `(time in ms, bytes produced so far)`, oldest first.
    readings: VecDeque<(u64, u64)>,
}

impl Usage {
    /// Takes a reading and returns the rate over the window ending now.
    pub fn push(&mut self, now_ms: u64, total_bytes: u64) -> Option<u32> {
        self.readings.push_back((now_ms, total_bytes));
        // Keep one reading at or beyond the window's start to measure from.
        while self.readings.len() > 2 && now_ms - self.readings[1].0 >= WINDOW_MS {
            self.readings.pop_front();
        }
        let (then_ms, then_bytes) = self.readings[0];
        let span = now_ms - then_ms;
        (span >= MIN_SPAN_MS).then(|| ((total_bytes - then_bytes) * 8 * 1000 / span) as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_no_figure_before_most_of_a_second_has_passed() {
        let mut usage = Usage::default();
        assert_eq!(usage.push(0, 0), None);
        assert_eq!(usage.push(500, 100_000), None);
        assert_eq!(usage.push(750, 150_000), Some(1_600_000));
    }

    #[test]
    fn the_rate_covers_the_last_second_only() {
        let mut usage = Usage::default();
        // Two busy seconds at 8 Mbps, read every 250 ms.
        for step in 0..=8u64 {
            usage.push(step * 250, step * 250_000);
        }
        assert_eq!(usage.push(2_250, 9 * 250_000), Some(8_000_000));
        // Then the screen goes still.
        assert_eq!(usage.push(2_500, 9 * 250_000), Some(6_000_000));
        assert_eq!(usage.push(3_250, 9 * 250_000), Some(0));
        assert!(usage.readings.len() <= 6, "old readings are dropped");
    }
}
