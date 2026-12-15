//! What the session hears of the window, and what a locked screen leaves of it.

use super::tests::*;
use super::*;
use crate::input::fingers::{Act, Button};
use crate::window::fake::{World, DISPLAY, DRAFT, LETTER, OTHER, SPOT};
use macremote_proto::buttons::{LEFT, RIGHT};
use macremote_proto::{Control, ViewOnly};
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// Looks for 750 ms, as often as a session does. Returns what was reported.
fn looks(hands: &mut TestHands, reported: &Receiver<Report>) -> Vec<Report> {
    for _ in 0..3 {
        hands.desktop.pass(Duration::from_millis(250));
        hands.look();
    }
    reported.try_iter().collect()
}

const ALLOWED: Report = Report::Control(Control::Allowed);

fn view_only(why: ViewOnly) -> Report {
    Report::Control(Control::ViewOnly(why))
}

#[test]
fn the_viewer_hears_of_a_dialog_and_of_its_end() {
    let (mut hands, recorder, reported) = start();
    assert_eq!(looks(&mut hands, &reported), [ALLOWED]);
    hands.desktop.change(|world| world.dialog = true);
    key(&mut hands, A, true, 0);
    pointer(&mut hands, 0.5, 0.5, LEFT, 1);
    assert_eq!(recorder.take(), []);
    assert_eq!(looks(&mut hands, &reported), [view_only(ViewOnly::Dialog)]);
    hands.desktop.change(|world| world.dialog = false);
    assert_eq!(looks(&mut hands, &reported), [ALLOWED]);
    hands.desktop.change(World::open_menu);
    assert_eq!(looks(&mut hands, &reported), [view_only(ViewOnly::Menu)]);
}

#[test]
fn a_window_that_loses_the_keyboard_is_behind_until_a_click_brings_it_back() {
    let (mut hands, recorder, reported) = start();
    hands.focus_gained();
    assert_eq!(looks(&mut hands, &reported), [ALLOWED]);
    // Command-N: the app opens another window in front.
    hands.desktop.change(|world| world.raise(DRAFT));
    key(&mut hands, A, true, 0);
    assert_eq!(looks(&mut hands, &reported), [view_only(ViewOnly::Behind)]);
    assert_eq!((recorder.take(), hands.desktop.raised.borrow().len()), (vec![], 0), "nothing is raised for that");
    hands.desktop.pass(Duration::from_millis(100));
    pointer(&mut hands, 0.0, 0.0, LEFT, 1);
    assert_eq!(reported.try_iter().collect::<Vec<_>>(), [ALLOWED], "with the click, not at the next look");
    assert_eq!(did(&recorder), [Did::Down(Button::Left, 100.0, 100.0)]);
}

#[test]
fn only_the_view_with_the_focus_is_behind() {
    let (mut hands, _, reported) = start();
    hands.desktop.change(|world| world.keyboard = Some(OTHER));
    assert_eq!(looks(&mut hands, &reported), [ALLOWED]);
    assert_eq!(looks(&mut hands, &reported), []);
    hands.desktop.raising = (0, |_, _| {}); // macOS does not let it
    hands.focus_gained();
    assert_eq!(looks(&mut hands, &reported), [view_only(ViewOnly::Behind)]);
    hands.let_go();
    assert_eq!(looks(&mut hands, &reported), [ALLOWED], "the focus went to another view");
}

/// The lock is all that changes here: the window still seems to have the
/// keyboard and to be in front, so nothing but the question about it helps.
#[test]
fn once_the_screen_is_locked_only_releases_are_posted() {
    let (mut hands, recorder, reported) = start();
    key(&mut hands, COMMAND_KEY, true, COMMAND);
    key(&mut hands, A, true, COMMAND);
    pointer(&mut hands, 0.0, 0.0, LEFT, 1);
    reported.try_iter().count();
    recorder.take();
    hands.desktop.change(|world| world.locked = true);
    pointer(&mut hands, 0.5, 0.5, LEFT, 0);
    pointer(&mut hands, 0.5, 0.5, 0, 1);
    for _ in 0..2 {
        key(&mut hands, S, true, 0);
        key(&mut hands, S, false, 0);
        pointer(&mut hands, 0.5, 0.5, 0, 0);
        pointer(&mut hands, 0.5, 0.5, RIGHT, 1);
        pointer(&mut hands, 0.5, 0.5, 0, 1);
        scroll(&mut hands, 0.5, 0.5);
        hands.focus_gained();
    }
    let acts = recorder.take();
    assert!(acts.iter().all(Act::lets_go), "{acts:?}");
    assert_eq!(acts.len(), 3, "both keys and the button, once each: {acts:?}");
    assert!(hands.desktop.raised.borrow().is_empty(), "nor is a window raised");
    assert_eq!(looks(&mut hands, &reported), [], "and nothing is said of the window");
}

#[test]
fn every_resize_is_answered_by_its_number_or_a_newer_one() {
    let (mut hands, _, reported) = start();
    let size = |width| macremote_proto::Size::new(width, 300).unwrap();
    hands.resize(1, size(500));
    hands.resize(2, size(600));
    hands.resize(3, size(16_000));
    for _ in 0..8 {
        hands.desktop.pass(Duration::from_millis(100));
        hands.look();
    }
    let resized = |report: &Report| matches!(report, Report::Resized { .. });
    assert_eq!(reported.try_iter().filter(resized).collect::<Vec<_>>(), [Report::Resized { request: 3 }]);
    assert_eq!(hands.desktop.world.borrow_mut().window(LETTER).bounds.width, DISPLAY.width - SPOT.x);
    hands.desktop.change(|world| world.dialog = true);
    hands.resize(4, size(500));
    assert!(reported.try_iter().any(|report| report == Report::Resized { request: 4 }), "refused, so at once");
}

#[test]
fn a_window_that_the_app_closed_but_kept_is_reported_once_the_app_has_said_so_for_a_while() {
    let (mut hands, _, reported) = start();
    assert_eq!(looks(&mut hands, &reported), [ALLOWED]);
    hands.desktop.change(|world| world.close(LETTER));
    // Minimised or on another Space: the app still has it.
    hands.desktop.still_has = Some(true);
    for _ in 0..8 {
        assert!(!looks(&mut hands, &reported).contains(&Report::Closed));
    }
    hands.desktop.still_has = None;
    for _ in 0..8 {
        assert_eq!(looks(&mut hands, &reported), [], "the app does not say");
    }
    hands.desktop.still_has = Some(false);
    assert_eq!(looks(&mut hands, &reported), []);
    let later: Vec<Report> = (0..8).flat_map(|_| looks(&mut hands, &reported)).collect();
    assert_eq!(later, [Report::Closed]);
}
