//! What is known about the connection while it lasts, and the ticker that
//! turns it into feedback for the host and the status text for the user.

use super::{Link, Standby, Ui};
use crate::stats::{DelayTracker, Rates};
use macremote_proto::Message;
use std::time::{Duration, Instant};

pub(super) const FEEDBACK_EVERY: Duration = Duration::from_millis(250);
/// The status text also goes to stderr this often, for logs.
const LOG_EVERY_TICKS: u32 = 20;
/// A notice stands in for the figures this long.
const NOTICE_FOR: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct Live {
    pub connected: bool,
    /// Protocol version of the host.
    pub version: u16,
    pub size: Option<(u32, u32)>,
    pub locked: bool,
    pub tracker: DelayTracker,
    pub rates: Rates,
    ticks: u32,
    /// Frames the decoder took, and frames it refused.
    pub decoded: u64,
    pub undecodable: u64,
    notice: Option<(Instant, String)>,
    /// When the user resumed, until the first picture after that is shown.
    resumed: Option<Instant>,
}

impl Live {
    /// After a pause what was measured before it says nothing.
    pub fn start_afresh(&mut self) {
        self.tracker.start_afresh();
        self.rates = Rates::default();
        self.resumed = Some(Instant::now());
    }

    /// A picture was shown.
    pub fn on_shown(&mut self) {
        self.decoded += 1;
        if let Some(since) = self.resumed.take() {
            eprintln!("resumed: the first picture came after {} ms", since.elapsed().as_millis());
        }
    }
}

impl Link {
    /// From the host's first answer to the end of the connection.
    pub fn connected(&self) -> bool {
        self.live.lock().unwrap().connected
    }

    /// Shows `text` in place of the figures for a moment.
    pub(super) fn notice(&self, text: impl Into<String>) {
        self.live.lock().unwrap().notice = Some((Instant::now(), text.into()));
    }

    pub(super) fn tick(&self, ui: &dyn Ui) {
        if self.standby() != Standby::Off {
            return;
        }
        let mut live = self.live.lock().unwrap();
        if !live.connected {
            return;
        }
        let feedback = live.tracker.take_feedback();
        live.rates.push(&feedback);
        let (fps, mbps, delay) = live.rates.summary(FEEDBACK_EVERY.as_secs_f64());
        let lost = match live.rates.lost() {
            0 => String::new(),
            frames => format!(" · {frames} lost"),
        };
        let mut text = match live.size {
            Some((w, h)) => format!(
                "{w}×{h} · {fps:.0} fps · {mbps:.1} Mbps · delay {delay} ms{lost} · {}",
                if live.locked { "Locked" } else { "Unlocked" }
            ),
            None => "Connected, waiting for video…".to_string(),
        };
        live.ticks += 1;
        if live.ticks.is_multiple_of(LOG_EVERY_TICKS) {
            eprintln!("{text} | decoded {}, refused {}", live.decoded, live.undecodable);
        }
        match &live.notice {
            Some((since, notice)) if since.elapsed() < NOTICE_FOR => text = notice.clone(),
            _ => live.notice = None,
        }
        drop(live);
        self.send(&Message::Feedback(feedback));
        ui.status(text);
    }
}
