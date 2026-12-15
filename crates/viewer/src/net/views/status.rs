//! What the ticker reports of a session with views.

use super::desktop::Desktop;
use super::Link;
use crate::net::live::Report;
use macremote_proto::{Message, StopReason};

impl Link {
    /// Tells the host how each view's video arrived since the last time.
    pub(in crate::net) fn views_interval(&self) -> Report {
        let desktop = self.desktop();
        let (mut picture, mut window, mut counts) = (None, None, Vec::new());
        let state = self.views();
        for run in state.runs() {
            let mut figures = run.view.figures.lock().unwrap();
            let (feedback, text) = figures.take_interval();
            run.line.send(&Message::Feedback(feedback));
            counts.push(format!("view {}: {}", run.key, figures.counts()));
            match run.key.is_desktop() {
                true => picture = text,
                false => window = text,
            }
        }
        Report { text: describe(desktop, picture, window), counts: counts.join(", ") }
    }
}

/// `picture` and `window` are the figures of Desktop and of a window.
fn describe(desktop: Desktop, picture: Option<String>, window: Option<String>) -> Option<String> {
    match desktop {
        Desktop::Off => Some(window.map_or("Remote Desktop is off".into(), |figures| format!("Window {figures}"))),
        Desktop::Starting | Desktop::On => picture,
        Desktop::Failed { reason, again } => {
            let why = match reason {
                StopReason::NoPermission => "The other Mac is not allowed to record its screen",
                StopReason::EncoderFailed => "The other Mac could not encode its screen",
                _ => "The other Mac could not show its screen",
            };
            Some(format!("{why}{}", if again { ", trying again…" } else { "" }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_says_why_there_is_no_desktop() {
        let failed = |reason, again| describe(Desktop::Failed { reason, again }, None, None).unwrap();
        assert!(failed(StopReason::CaptureFailed, true).ends_with("trying again…"));
        assert!(failed(StopReason::NoPermission, false).ends_with("record its screen"));
        assert_eq!(describe(Desktop::Off, None, None).unwrap(), "Remote Desktop is off");
        assert_eq!(describe(Desktop::Starting, None, None), None);
    }

    #[test]
    fn a_window_has_the_status_only_while_desktop_is_off() {
        let (picture, window) = (Some("1×1".to_string()), Some("2×2".to_string()));
        assert_eq!(describe(Desktop::On, picture.clone(), window.clone()), picture);
        assert_eq!(describe(Desktop::Off, None, window).unwrap(), "Window 2×2");
    }
}
