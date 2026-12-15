//! What is known about the connection while it lasts, and the ticker that
//! turns it into feedback for the host and the status text for the user.

use super::{Link, Session, Standby, Ui};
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
    pub locked: bool,
    ticks: u32,
    notice: Option<(Instant, String)>,
}

impl Live {
    /// Counts a tick, and says whether its text is for the log as well.
    fn tick(&mut self) -> bool {
        self.ticks += 1;
        self.ticks.is_multiple_of(LOG_EVERY_TICKS)
    }

    /// What the user reads: `text`, or for a moment a notice in its place.
    fn shown(&mut self, text: String) -> String {
        match &self.notice {
            Some((since, notice)) if since.elapsed() < NOTICE_FOR => notice.clone(),
            _ => {
                self.notice = None;
                text
            }
        }
    }
}

impl Link {
    /// From the host's first answer to the end of the connection.
    pub fn connected(&self) -> bool {
        self.live.lock().unwrap().connected
    }

    /// Whether the host's screen is locked, as far as it has said.
    pub fn locked(&self) -> bool {
        self.live.lock().unwrap().locked
    }

    /// Shows `text` in place of the figures for a moment.
    pub(super) fn notice(&self, text: impl Into<String>) {
        self.live.lock().unwrap().notice = Some((Instant::now(), text.into()));
    }

    pub(super) fn tick(&self, ui: &dyn Ui) {
        if self.standby() != Standby::Off || !self.connected() {
            return;
        }
        let report = match self.session() {
            Session::Views => {
                self.views_tick(ui);
                self.views_interval()
            }
            _ => {
                let mut figures = self.desktop.figures.lock().unwrap();
                let (feedback, text) = figures.take_interval();
                self.send(&Message::Feedback(feedback));
                Report { text, counts: figures.counts() }
            }
        };
        let mut live = self.live.lock().unwrap();
        let text = match report.text {
            Some(text) => format!("{text} · {}", if live.locked { "Locked" } else { "Unlocked" }),
            None => "Connected, waiting for video…".to_string(),
        };
        if live.tick() {
            eprintln!("{text} | {}", report.counts);
        }
        let shown = live.shown(text);
        drop(live);
        ui.status(shown);
    }
}

/// What a tick finds.
pub(super) struct Report {
    /// `None` while there is no picture yet.
    pub text: Option<String>,
    /// For the log.
    pub counts: String,
}
