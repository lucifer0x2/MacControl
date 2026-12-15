//! What a window says in place of its picture, or below it.

use super::gate::Situation;
use crate::helper::Cover;
use macremote_proto::{Control, StopReason, ViewOnly};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Words {
    None,
    /// Over all of the window, as there is no picture: a title, and what to do.
    InPlace(String, String),
    /// On one line at the bottom, clear of most of the picture.
    Below(String),
}

/// `pausing` is whether keys are kept back because others were.
pub(super) fn words(situation: &Situation, host: &str, pausing: bool) -> Words {
    let in_place = |title: &str, hint: &str| Words::InPlace(title.into(), hint.into());
    let reason = match situation.cover {
        Some(Cover::Paused) => return in_place("Paused", "Resume the session in MacControl."),
        Some(Cover::ConnectionLost) => {
            return in_place("Connection Lost", &format!("The window stays open on {host}."));
        }
        Some(Cover::Stopped(reason)) => reason,
        None if !situation.picture => return in_place("Connecting…", ""),
        None => return situation.control().map_or(Words::None, |control| below(control, host, pausing)),
    };
    match reason {
        StopReason::Locked => {
            in_place(&format!("{host} Is Locked"), "Turn on Remote Desktop in MacControl to unlock it.")
        }
        StopReason::SourceClosed => in_place("Window Closed", &format!("It is no longer open on {host}.")),
        StopReason::NotAvailable => in_place("Window Not Available", &format!("{host} cannot show it any more.")),
        StopReason::NoPermission => {
            let hint = format!("Allow MacRemote Host under Privacy & Security > Screen Recording on {host}.");
            in_place("Not Allowed to Show the Window", &hint)
        }
        StopReason::CaptureFailed => in_place("No Picture", &format!("{host} could not record the window.")),
        StopReason::EncoderFailed => in_place("No Picture", &format!("{host} could not encode the window.")),
        StopReason::Asked => in_place("Stopped", ""),
    }
}

fn below(control: Control, host: &str, pausing: bool) -> Words {
    let Control::ViewOnly(why) = control else {
        let kept = format!(
            "The last keys were not typed on {host}. Stop for a moment, or click into the text, then check it."
        );
        return if pausing { Words::Below(kept) } else { Words::None };
    };
    Words::Below(match why {
        ViewOnly::NoPermission => format!("View only: allow MacRemote Host under Accessibility on {host}."),
        ViewOnly::NotIdentified => format!("View only: {host} cannot tell for certain which window this is."),
        ViewOnly::Dialog => "View only: the app has a dialog open that only Remote Desktop shows.".into(),
        ViewOnly::NotOnScreen => format!("View only: the window is minimized, hidden or in another Space on {host}."),
        ViewOnly::Menu => {
            format!(
                "A menu is open on {host}. Press Esc or click in the window to close it, or see it in Remote Desktop."
            )
        }
        ViewOnly::Behind => format!("Another window is in front on {host}. Click here to bring this one back."),
        ViewOnly::Busy => {
            format!(
                "The app is slow on {host}, and the last keys were not typed. Stop for a moment, then check the text."
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::{Size, ViewKey, WindowState};

    fn showing(control: Control) -> Situation {
        let points = Size::new(8, 6).unwrap();
        let state = WindowState { geometry: 1, points, pixels: points, first_frame: 0, control, resize: None };
        let key = ViewKey { view: 1, generation: 1 };
        Situation { cover: None, picture: true, state: Some((key, state)), in_step: true }
    }

    #[test]
    fn a_picture_that_can_be_used_needs_no_words() {
        assert_eq!(words(&showing(Control::Allowed), "studio", false), Words::None);
        let nothing_yet = Situation::default();
        assert!(matches!(words(&nothing_yet, "studio", false), Words::InPlace(title, _) if title == "Connecting…"));
    }

    #[test]
    fn keys_that_are_kept_back_are_told_of_also_when_nothing_else_is_wrong() {
        let Words::Below(kept) = words(&showing(Control::Allowed), "studio", true) else { panic!() };
        assert!(kept.contains("not typed on studio") && kept.contains("Stop") && kept.contains("click"));
        let dialog = Control::ViewOnly(ViewOnly::Dialog);
        assert_eq!(
            words(&showing(dialog), "studio", true),
            words(&showing(dialog), "studio", false),
            "the reason counts"
        );
    }

    #[test]
    fn what_is_open_unseen_is_told_without_hiding_the_picture() {
        let Words::Below(menu) = words(&showing(Control::ViewOnly(ViewOnly::Menu)), "studio", false) else { panic!() };
        assert!(menu.contains("menu is open on studio") && menu.contains("Esc") && menu.contains("click"));
        let Words::Below(behind) = words(&showing(Control::ViewOnly(ViewOnly::Behind)), "studio", false) else {
            panic!()
        };
        assert!(behind.contains("in front on studio") && behind.contains("Click here"));
        let Words::Below(busy) = words(&showing(Control::ViewOnly(ViewOnly::Busy)), "studio", false) else { panic!() };
        assert!(busy.contains("not typed") && busy.contains("check"), "a text may be cut off");
        assert!(busy.contains("Stop"), "as long as keys come, none is typed");
        for why in [ViewOnly::NoPermission, ViewOnly::NotIdentified, ViewOnly::Dialog, ViewOnly::NotOnScreen] {
            let words = words(&showing(Control::ViewOnly(why)), "studio", false);
            assert!(matches!(words, Words::Below(text) if text.starts_with("View only: ")), "{why:?}");
        }
    }

    #[test]
    fn a_cover_says_why_also_over_a_window_that_could_be_used() {
        let covered = |cover| words(&Situation { cover: Some(cover), ..showing(Control::Allowed) }, "studio", true);
        let title = |words| if let Words::InPlace(title, _) = words { title } else { panic!("the picture is gone") };
        assert_eq!(title(covered(Cover::Stopped(StopReason::Locked))), "studio Is Locked");
        assert_eq!(title(covered(Cover::Paused)), "Paused");
        assert_eq!(title(covered(Cover::ConnectionLost)), "Connection Lost");
        assert_eq!(title(covered(Cover::Stopped(StopReason::SourceClosed))), "Window Closed");
    }
}
