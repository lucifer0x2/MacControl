//! Once-a-second figures from the pacer's thread, printed to standard error
//! when `MACREMOTE_PACER_TRACE` is set. They tell a pacer that runs late
//! (ordinary timers after all) from one that QUIC feeds too slowly.

use crate::realtime::Clock;
use std::time::Duration;

pub struct Trace {
    enabled: bool,
    precise: bool,
    period_started: u64,
    packets: u64,
    send_errors: u64,
    /// Times the queue was found empty.
    idle: u64,
    queued: u64,
    late_ticks: u64,
    latest_ticks: u64,
}

impl Trace {
    pub fn new(clock: &Clock, precise: bool) -> Trace {
        Trace {
            enabled: std::env::var_os("MACREMOTE_PACER_TRACE").is_some(),
            precise,
            period_started: clock.now(),
            packets: 0,
            send_errors: 0,
            idle: 0,
            queued: 0,
            late_ticks: 0,
            latest_ticks: 0,
        }
    }

    pub fn idle(&mut self) {
        self.idle += 1;
    }

    /// One packet left; `queued` more were waiting, the send `failed` or
    /// not, and the thread then woke `late_ticks` after its slot.
    pub fn packet(&mut self, clock: &Clock, rate_bps: u64, queued: usize, failed: bool, late_ticks: u64) {
        if !self.enabled {
            return;
        }
        self.packets += 1;
        self.send_errors += failed as u64;
        self.queued += queued as u64;
        self.late_ticks += late_ticks;
        self.latest_ticks = self.latest_ticks.max(late_ticks);
        if clock.now() - self.period_started < clock.ticks(Duration::from_secs(1)) {
            return;
        }
        let microsecond = clock.ticks(Duration::from_micros(1)).max(1);
        eprintln!(
            "pacer: {} packets at {} Mbps, {} send errors, queue empty {} times, mean queue {:.1}, \
             late mean {} us max {} us, precise timing {}",
            self.packets,
            rate_bps / 1_000_000,
            self.send_errors,
            self.idle,
            self.queued as f64 / self.packets as f64,
            self.late_ticks / self.packets / microsecond,
            self.latest_ticks / microsecond,
            self.precise,
        );
        *self = Trace { enabled: true, precise: self.precise, ..Trace::new(clock, self.precise) };
    }
}
