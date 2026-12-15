//! The menus of the window's app: read, and an item chosen only for the window.

use super::tests::*;
use super::*;
use crate::window::fake::{DRAFT, LETTER};
use macremote_proto::{MenuItem, MenuOutcome, Name, ViewOnly};
use std::sync::mpsc::Receiver;

fn item(title: &str, items: Vec<MenuItem>) -> MenuItem {
    MenuItem { title: Name::new(title), enabled: true, items, ..MenuItem::default() }
}

fn menus() -> Vec<MenuItem> {
    vec![item("File", vec![item("Save", vec![])]), item("Format", vec![item("Font", vec![item("Bold", vec![])])])]
}

fn outcome(reported: &Receiver<Report>) -> MenuOutcome {
    match reported.try_iter().last() {
        Some(Report::MenuPressed { request: 7, outcome }) => outcome,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_menus_are_read_for_the_viewer_with_or_without_the_focus() {
    let (mut hands, _, reported) = start();
    hands.desktop.menus = menus();
    hands.menus(3);
    let heard = reported.try_iter().find(|report| matches!(report, Report::Menus { .. }));
    assert_eq!(heard, Some(Report::Menus { request: 3, menus: menus() }));
}

#[test]
fn an_item_is_chosen_for_the_window_with_the_focus_only() {
    let (mut hands, recorder, reported) = start();
    hands.desktop.menus = menus();
    hands.press_menu(7, &[0, 0], "Save");
    assert_eq!(outcome(&reported), MenuOutcome::Refused(ViewOnly::Behind), "the focus went elsewhere");
    hands.focus_gained();
    hands.press_menu(7, &[1, 0, 0], "Bold");
    assert_eq!(outcome(&reported), MenuOutcome::Done);
    hands.press_menu(7, &[0, 0], "Save As…");
    assert_eq!(outcome(&reported), MenuOutcome::Changed, "the item has another title now");
    hands.press_menu(7, &[1, 0], "Font");
    assert_eq!(outcome(&reported), MenuOutcome::Changed, "it only opens a submenu");
    assert_eq!(*hands.desktop.chosen.borrow(), [vec![1, 0, 0]]);
    assert_eq!(recorder.take(), [], "no key or click for it");
}

#[test]
fn a_dialog_or_a_locked_screen_keeps_the_item_from_being_chosen() {
    let (mut hands, _, reported) = start();
    hands.desktop.menus = menus();
    hands.focus_gained();
    hands.desktop.change(|world| world.dialog = true);
    hands.press_menu(7, &[0, 0], "Save");
    assert_eq!(outcome(&reported), MenuOutcome::Refused(ViewOnly::Dialog));
    hands.desktop.change(|world| world.dialog = false);
    hands.desktop.change(|world| world.locked = true);
    hands.press_menu(7, &[0, 0], "Save");
    assert!(matches!(outcome(&reported), MenuOutcome::Refused(_)));
    assert!(hands.desktop.chosen.borrow().is_empty());
}

#[test]
fn a_window_behind_another_of_its_app_is_brought_forward_first() {
    let (mut hands, _, reported) = start();
    hands.desktop.menus = menus();
    hands.focus_gained();
    // Command-N: the app opened another window in front.
    hands.desktop.change(|world| world.raise(DRAFT));
    let before = hands.desktop.raised.borrow().len();
    hands.press_menu(7, &[0, 0], "Save");
    assert_eq!(outcome(&reported), MenuOutcome::Done);
    assert_eq!(hands.desktop.raised.borrow()[before..], [LETTER], "raised for it");
}
