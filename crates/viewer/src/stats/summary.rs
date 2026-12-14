//! What a whole session looked like, for measurement runs: how late frames
//! were and how long the picture stood still.

use std::fmt;

/// A pause between two frames longer than this is one a person notices.
const STALL_MS: u64 = 100;

#[derive(Debug, Default)]
pub struct Summary {
    delays_ms: Vec<u16>,
    last_arrival_ms: Option<u64>,
    longest_pause_ms: u64,
    stalls: u32,
    stalled_ms: u64,
    lost: u64,
    repaired: u64,
}

impl Summary {
    /// `delay_ms` is the frame's delay over the lowest seen.
    pub fn on_frame(&mut self, delay_ms: u16, arrival_ms: u64) {
        self.delays_ms.push(delay_ms);
        if let Some(pause) = self.last_arrival_ms.map(|last| arrival_ms.saturating_sub(last)) {
            self.longest_pause_ms = self.longest_pause_ms.max(pause);
            if pause > STALL_MS {
                self.stalls += 1;
                self.stalled_ms += pause;
            }
        }
        self.last_arrival_ms = Some(arrival_ms);
    }

    /// The time to the next frame is the user's doing and does not count.
    pub fn pause(&mut self) {
        self.last_arrival_ms = None;
    }

    pub fn on_losses(&mut self, lost: u32, repaired: u32) {
        self.lost += lost as u64;
        self.repaired += repaired as u64;
    }

    fn delay_at(&self, sorted: &[u16], share: f64) -> u16 {
        let last = sorted.len().saturating_sub(1);
        sorted.get((last as f64 * share).ceil() as usize).copied().unwrap_or(0)
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut sorted = self.delays_ms.clone();
        sorted.sort_unstable();
        let late = sorted.iter().filter(|delay| **delay as u64 > STALL_MS).count();
        write!(
            f,
            "{} frames: delay median {} ms, p95 {} ms, p99 {} ms, worst {} ms, {} over {STALL_MS} ms | \
             {} pauses over {STALL_MS} ms ({} ms in all), longest {} ms | {} frames lost, {} repaired",
            sorted.len(),
            self.delay_at(&sorted, 0.5),
            self.delay_at(&sorted, 0.95),
            self.delay_at(&sorted, 0.99),
            sorted.last().copied().unwrap_or(0),
            late,
            self.stalls,
            self.stalled_ms,
            self.longest_pause_ms,
            self.lost,
            self.repaired,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_and_pauses_are_summed_up() {
        let mut s = Summary::default();
        for (delay, arrival) in [(0, 0), (10, 33), (150, 250), (20, 283), (5, 600)] {
            s.on_frame(delay, arrival);
        }
        s.on_losses(3, 1);
        s.on_losses(1, 1);
        assert_eq!(
            s.to_string(),
            "5 frames: delay median 10 ms, p95 150 ms, p99 150 ms, worst 150 ms, 1 over 100 ms | \
             2 pauses over 100 ms (534 ms in all), longest 317 ms | 4 frames lost, 2 repaired"
        );
    }

    #[test]
    fn an_empty_session_is_all_zeroes() {
        assert!(Summary::default().to_string().starts_with("0 frames: delay median 0 ms"));
    }
}
