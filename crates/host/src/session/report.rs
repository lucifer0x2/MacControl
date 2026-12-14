//! The session's periodic log line: what was encoded, what the path did,
//! what the viewer lost.

use super::video::Video;
use crate::adapt::Target;
use crate::encoder::Counters;
use macremote_transport::PathReport;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

pub struct Reporter {
    counters: Arc<Counters>,
    skipped: Arc<AtomicU64>,
    video: Arc<Video>,
    /// Frames produced, frames dropped by the encoder, bytes, frames skipped.
    last_counts: (u64, u64, u64, u64),
    /// Frames lost and repaired at the viewer, fragments sent again,
    /// recoveries, frames not sent.
    last_losses: (u64, u64, u64, u64, u64),
    last_path: PathReport,
    last_ms: u64,
}

impl Reporter {
    pub fn new(counters: Arc<Counters>, skipped: Arc<AtomicU64>, video: Arc<Video>) -> Reporter {
        Reporter {
            counters,
            skipped,
            video,
            last_counts: (0, 0, 0, 0),
            last_losses: (0, 0, 0, 0, 0),
            last_path: PathReport::default(),
            last_ms: 0,
        }
    }

    /// The line for the time since the previous call.
    pub fn line(
        &mut self,
        now_ms: u64,
        target: &Target,
        backlog_ms: u32,
        viewer_delay_ms: Option<u32>,
        path: PathReport,
    ) -> String {
        let counts = (
            self.counters.produced.load(Relaxed),
            self.counters.dropped.load(Relaxed),
            self.counters.bytes.load(Relaxed),
            self.skipped.load(Relaxed),
        );
        let seen = &self.video.counters;
        let losses = (
            seen.lost.load(Relaxed),
            seen.repaired.load(Relaxed),
            seen.fragments_resent.load(Relaxed),
            seen.recoveries.load(Relaxed),
            seen.unsent.load(Relaxed),
        );
        let secs = ((now_ms - self.last_ms) as f64 / 1000.0).max(0.001);
        let packets = path.sent_packets - self.last_path.sent_packets;
        let lost = path.lost_packets - self.last_path.lost_packets;
        let line = format!(
            "{}x{}@{} target {:.1} Mbps | sent {:.1} fps {:.2} Mbps | encoder dropped {} skipped {} | \
             backlog {} ms, viewer median delay {:?} ms | viewer lost {} repaired {} frames, {} fragments resent, \
             {} frames unsent, {} recoveries | path rtt {:.0} ms, lost {:.2}% of {} packets, pacing {:.0} Mbps",
            target.width,
            target.height,
            target.fps,
            target.bitrate_bps as f64 / 1e6,
            (counts.0 - self.last_counts.0) as f64 / secs,
            (counts.2 - self.last_counts.2) as f64 * 8.0 / secs / 1e6,
            counts.1 - self.last_counts.1,
            counts.3 - self.last_counts.3,
            backlog_ms,
            viewer_delay_ms,
            losses.0 - self.last_losses.0,
            losses.1 - self.last_losses.1,
            losses.2 - self.last_losses.2,
            losses.4 - self.last_losses.4,
            losses.3 - self.last_losses.3,
            path.rtt.as_secs_f64() * 1e3,
            100.0 * lost as f64 / packets.max(1) as f64,
            packets,
            path.pacing_bps as f64 / 1e6,
        );
        self.last_counts = counts;
        self.last_losses = losses;
        self.last_path = path;
        self.last_ms = now_ms;
        line
    }
}
