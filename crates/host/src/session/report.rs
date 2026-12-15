//! The session's periodic log lines: what was encoded, what the viewer lost
//! of it, and what the path did.

use super::video::Video;
use crate::adapt::Target;
use crate::stage::Counters;
use macremote_transport::PathReport;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

/// For one picture.
pub struct Reporter {
    counters: Arc<Counters>,
    skipped: Arc<AtomicU64>,
    video: Arc<Video>,
    /// Frames produced, frames dropped by the encoder, bytes, frames skipped.
    last_counts: [u64; 4],
    /// Frames lost and repaired at the viewer, fragments sent again,
    /// recoveries, frames not sent.
    last_losses: [u64; 5],
    last_ms: u64,
}

/// What became of each count since the last time.
fn since<const N: usize>(last: &mut [u64; N], now: [u64; N]) -> [u64; N] {
    let before = std::mem::replace(last, now);
    std::array::from_fn(|index| now[index] - before[index])
}

impl Reporter {
    pub fn new(now_ms: u64, counters: Arc<Counters>, skipped: Arc<AtomicU64>, video: Arc<Video>) -> Reporter {
        Reporter { counters, skipped, video, last_counts: [0; 4], last_losses: [0; 5], last_ms: now_ms }
    }

    /// The line for the time since the previous call.
    pub fn line(&mut self, now_ms: u64, target: &Target, backlog_ms: u32, viewer_delay_ms: Option<u32>) -> String {
        let counters = &self.counters;
        let counts = [&counters.produced, &counters.dropped, &counters.bytes, &self.skipped].map(|n| n.load(Relaxed));
        let [produced, dropped, bytes, skipped] = since(&mut self.last_counts, counts);
        let seen = &self.video.counters;
        let losses =
            [&seen.lost, &seen.repaired, &seen.fragments_resent, &seen.recoveries, &self.video.shipping.unsent]
                .map(|n| n.load(Relaxed));
        let [lost, repaired, resent, recoveries, unsent] = since(&mut self.last_losses, losses);
        let secs = ((now_ms - self.last_ms) as f64 / 1000.0).max(0.001);
        self.last_ms = now_ms;
        format!(
            "{}x{}@{} target {:.1} Mbps | sent {:.1} fps {:.2} Mbps | encoder dropped {dropped} skipped {skipped} | \
             backlog {backlog_ms} ms, viewer median delay {viewer_delay_ms:?} ms | viewer lost {lost} repaired \
             {repaired} frames, {resent} fragments resent, {unsent} frames unsent, {recoveries} recoveries",
            target.width,
            target.height,
            target.fps,
            target.bitrate_bps as f64 / 1e6,
            produced as f64 / secs,
            bytes as f64 * 8.0 / secs / 1e6,
        )
    }
}

/// For the path that all pictures share.
#[derive(Default)]
pub struct PathReporter {
    last: PathReport,
}

impl PathReporter {
    pub fn line(&mut self, path: PathReport) -> String {
        let packets = path.sent_packets - self.last.sent_packets;
        let lost = path.lost_packets - self.last.lost_packets;
        self.last = path;
        format!(
            "path rtt {:.0} ms, lost {:.2}% of {} packets, pacing {:.0} Mbps",
            path.rtt.as_secs_f64() * 1e3,
            100.0 * lost as f64 / packets.max(1) as f64,
            packets,
            path.pacing_bps as f64 / 1e6,
        )
    }
}
