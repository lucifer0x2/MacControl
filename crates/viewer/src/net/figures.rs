//! What is measured about one view's video, for its host and for the status
//! text.

use super::live::FEEDBACK_EVERY;
use crate::stats::{DelayTracker, Rates};
use macremote_proto::Feedback;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Figures {
    pub size: Option<(u32, u32)>,
    pub tracker: DelayTracker,
    rates: Rates,
    /// Frames the decoder took, and frames it refused.
    pub decoded: u64,
    pub undecodable: u64,
    /// What the user did, and when, until the first picture after that is shown.
    awaited: Option<(&'static str, Instant)>,
}

impl Figures {
    /// The video starts anew after the user did `what`, and what was measured
    /// before says nothing about it.
    pub fn start_afresh(&mut self, what: &'static str) {
        self.tracker.start_afresh();
        self.rates = Rates::default();
        self.awaited = Some((what, Instant::now()));
    }

    /// There is no picture any more.
    pub fn stop(&mut self) {
        (self.size, self.awaited) = (None, None);
    }

    /// A picture was shown.
    pub fn on_shown(&mut self) {
        self.decoded += 1;
        if let Some((what, since)) = self.awaited.take() {
            eprintln!("{what}: the first picture came after {} ms", since.elapsed().as_millis());
        }
    }

    /// Ends an interval of `FEEDBACK_EVERY`: what the host is told about it, and
    /// the text for the user once there is a picture.
    pub fn take_interval(&mut self) -> (Feedback, Option<String>) {
        let feedback = self.tracker.take_feedback();
        self.rates.push(&feedback);
        let (fps, mbps, delay) = self.rates.summary(FEEDBACK_EVERY.as_secs_f64());
        let lost = match self.rates.lost() {
            0 => String::new(),
            frames => format!(" · {frames} lost"),
        };
        let text = self.size.map(|(w, h)| format!("{w}×{h} · {fps:.0} fps · {mbps:.1} Mbps · delay {delay} ms{lost}"));
        (feedback, text)
    }

    /// For the log.
    pub fn counts(&self) -> String {
        format!("decoded {}, refused {}", self.decoded, self.undecodable)
    }
}
