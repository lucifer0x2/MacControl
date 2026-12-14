//! How fast the pacer may send.
//!
//! On this path loss comes from bursts overflowing a small queue, not from a
//! full link, and the stream's sender (the video encoder) has its own rate
//! control driven by delay. Backing off on every loss, as QUIC's stock
//! controllers do, only starves it. So the default controller here leaves
//! QUIC's window open and its pacer off, and steers the rate of our own pacer
//! (see `pacer`): a fixed ceiling, lowered only after a round of heavy loss,
//! never below one and a half times what the path was just seen to deliver,
//! and eased back afterwards.
//!
//! The floor matters. Loss here also comes in episodes that have nothing to
//! do with our rate; in the first run on the real host one such second took a
//! floorless version from 50 to 8 Mbps under a 20 Mbps stream, and the
//! backlog that built behind the pacer cost two seconds of delay.

use quinn::congestion::{BbrConfig, Controller, ControllerFactory, CubicConfig};
use quinn_proto::RttEstimator;
use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Above `u32::MAX` QUIC stops pacing; it also never limits what is in flight.
/// The send window does that.
const OPEN_WINDOW: u64 = 1 << 40;
/// Loss is judged over rounds of this length.
const ROUND: Duration = Duration::from_millis(100);
/// A round with less traffic than this says nothing about the path.
const BUSY_ROUND_BYTES: u64 = 50 * 1200;
/// Share of a busy round that may be lost before the rate is lowered. High,
/// and with a quick recovery, because measured loss on the path (0.02% to
/// 0.8% under sustained sending) did not depend on the rate between 20 and
/// 70 Mbps: it comes in short episodes that slowing down does not prevent.
const LOSS_TOLERATED: f64 = 0.10;
const BACKOFF: f64 = 0.8;
const RECOVERY: f64 = 1.05;
const MIN_PACING_BPS: u64 = 2_000_000;
/// The rate stays this far above the best delivery rate of the last rounds.
const DELIVERY_HEADROOM: f64 = 1.5;
const DELIVERY_ROUNDS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// The controller described above.
    Ceiling,
    /// QUIC's stock controllers, for comparison; the pacer then runs at its
    /// ceiling and only smooths what they release.
    Cubic,
    Bbr,
}

impl Algorithm {
    pub fn parse(name: &str) -> Option<Algorithm> {
        match name {
            "ceiling" => Some(Algorithm::Ceiling),
            "cubic" => Some(Algorithm::Cubic),
            "bbr" => Some(Algorithm::Bbr),
            _ => None,
        }
    }
}

/// `pacing_bps` is the rate the pacer reads; it starts at `max_pacing_bps`.
pub fn factory(
    algorithm: Algorithm,
    pacing_bps: Arc<AtomicU64>,
    max_pacing_bps: u64,
) -> Arc<dyn ControllerFactory + Send + Sync> {
    pacing_bps.store(max_pacing_bps, Relaxed);
    match algorithm {
        Algorithm::Ceiling => Arc::new(CeilingFactory { pacing_bps, max_pacing_bps }),
        Algorithm::Cubic => Arc::new(CubicConfig::default()),
        Algorithm::Bbr => Arc::new(BbrConfig::default()),
    }
}

struct CeilingFactory {
    pacing_bps: Arc<AtomicU64>,
    max_pacing_bps: u64,
}

impl ControllerFactory for CeilingFactory {
    fn build(self: Arc<Self>, now: Instant, _current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Ceiling {
            pacing_bps: self.pacing_bps.clone(),
            max_pacing_bps: self.max_pacing_bps,
            round_started: now,
            acked: 0,
            lost: 0,
            delivered_bps: [0; DELIVERY_ROUNDS],
            rounds: 0,
        })
    }
}

#[derive(Clone)]
struct Ceiling {
    pacing_bps: Arc<AtomicU64>,
    max_pacing_bps: u64,
    round_started: Instant,
    acked: u64,
    lost: u64,
    /// What the last rounds delivered, as a ring.
    delivered_bps: [u64; DELIVERY_ROUNDS],
    rounds: usize,
}

impl Ceiling {
    fn account(&mut self, now: Instant, acked: u64, lost: u64) {
        self.acked += acked;
        self.lost += lost;
        let elapsed = now.saturating_duration_since(self.round_started);
        if elapsed >= ROUND {
            self.delivered_bps[self.rounds % DELIVERY_ROUNDS] =
                (self.acked as f64 * 8.0 / elapsed.as_secs_f64()) as u64;
            self.rounds += 1;
            let best = self.delivered_bps.iter().copied().max().unwrap_or(0);
            let floor = ((best as f64 * DELIVERY_HEADROOM) as u64).max(MIN_PACING_BPS);
            let rate = next_rate(self.pacing_bps.load(Relaxed), self.max_pacing_bps, floor, self.acked, self.lost);
            self.pacing_bps.store(rate, Relaxed);
            (self.round_started, self.acked, self.lost) = (now, 0, 0);
        }
    }
}

/// The pacing rate after a round in which this many bytes were acknowledged
/// and lost. A lowered rate stays at or above `floor`.
fn next_rate(rate: u64, max: u64, floor: u64, acked: u64, lost: u64) -> u64 {
    let total = acked + lost;
    if total >= BUSY_ROUND_BYTES && lost as f64 > LOSS_TOLERATED * total as f64 {
        ((rate as f64 * BACKOFF) as u64).max(floor).min(max)
    } else {
        ((rate as f64 * RECOVERY) as u64 + 1).min(max)
    }
}

impl Controller for Ceiling {
    fn on_ack(&mut self, now: Instant, _sent: Instant, bytes: u64, _app_limited: bool, _rtt: &RttEstimator) {
        self.account(now, bytes, 0);
    }

    fn on_congestion_event(&mut self, now: Instant, _sent: Instant, _is_persistent_congestion: bool, lost_bytes: u64) {
        self.account(now, 0, lost_bytes);
    }

    fn on_mtu_update(&mut self, _new_mtu: u16) {}

    fn window(&self) -> u64 {
        OPEN_WINDOW
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        OPEN_WINDOW
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests;
