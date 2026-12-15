use super::super::keys::{COMMAND, SHIFT};
use super::*;
use macremote_proto::{buttons, ScrollPhase, ViewOnly};

const A: u16 = 0;
const S: u16 = 1;
const ESCAPE: u16 = 53;
const SHIFT_KEY: u16 = 56;
const MIDDLE: Spot = Spot { x: 0.5, y: 0.5 };
const BESIDE: Spot = Spot { x: 1.25, y: -0.5 };

fn key(code: u16, down: bool, flags: u32) -> WindowEvent {
    WindowEvent::Key { code, down, flags }
}

fn pointer(x: f32, y: f32, buttons: u8, clicks: u8) -> WindowEvent {
    WindowEvent::Pointer { x, y, buttons, clicks }
}

#[test]
fn keys_go_down_repeat_and_come_up() {
    let mut hands = Hands::default();
    assert_eq!(hands.key(A, true, 0, true), Some(key(A, true, 0)));
    assert_eq!(hands.key(A, true, 0, true), Some(key(A, true, 0)), "it repeats");
    assert_eq!(hands.key(A, false, 0, true), Some(key(A, false, 0)));
    assert_eq!(hands.let_go(None), []);
}

#[test]
fn the_release_of_a_key_that_the_host_never_saw_stays_here() {
    let mut hands = Hands::default();
    // Minimizing: Command-M stayed here, then Command was let go before the M.
    assert_eq!(hands.key(46, false, 0, true), None);
    assert_eq!(hands.modifier(COMMAND_KEY, false, 0, true), []);
    assert_eq!(hands.key(A, true, 0, false), None, "view only");
    assert_eq!(hands.key(A, false, 0, true), None, "also once it is allowed");
}

#[test]
fn losing_the_focus_lets_go_of_everything_the_last_first() {
    let mut hands = Hands::default();
    hands.modifier(SHIFT_KEY, true, SHIFT, true);
    hands.key(A, true, SHIFT, true);
    hands.key(S, true, SHIFT, true);
    hands.button(MIDDLE, buttons::LEFT, true, 1, true);
    hands.moved(Spot { x: 0.25, y: 0.75 }, true);
    let expected = [key(S, false, 0), key(A, false, 0), key(SHIFT_KEY, false, 0), pointer(0.25, 0.75, 0, 1)];
    assert_eq!(hands.let_go(None), expected);
    assert_eq!(hands.let_go(None), [], "once");
    assert_eq!(hands.key(A, false, 0, true), None);
    assert_eq!(hands.modifier(SHIFT_KEY, false, 0, true), []);
    assert_eq!(hands.button(MIDDLE, buttons::LEFT, false, 1, true), None);
}

#[test]
fn a_key_let_go_while_command_was_down_comes_up_with_it() {
    let mut hands = Hands::default();
    hands.key(A, true, 0, true);
    assert_eq!(hands.modifier(COMMAND_KEY, true, COMMAND, true), [key(COMMAND_KEY, true, COMMAND)]);
    assert_eq!(hands.shortcut(S, COMMAND), [key(S, true, COMMAND), key(S, false, COMMAND)]);
    assert_eq!(hands.modifier(COMMAND_KEY, false, 0, true), [key(A, false, 0), key(COMMAND_KEY, false, 0)]);
}

#[test]
fn caps_lock_is_not_held() {
    let mut hands = Hands::default();
    assert_eq!(hands.modifier(CAPS_LOCK_KEY, true, 1 << 16, true), [key(CAPS_LOCK_KEY, true, 1 << 16)]);
    assert_eq!(hands.let_go(None), []);
    assert_eq!(hands.modifier(CAPS_LOCK_KEY, false, 0, true), [key(CAPS_LOCK_KEY, false, 0)]);
    assert_eq!(hands.modifier(CAPS_LOCK_KEY, true, 1 << 16, false), []);
}

#[test]
fn nothing_beside_the_picture_is_for_the_host() {
    let mut hands = Hands::default();
    assert_eq!(hands.button(BESIDE, buttons::LEFT, true, 1, true), None);
    assert_eq!(hands.moved(MIDDLE, true), Some(pointer(0.5, 0.5, 0, 0)), "that press is not dragged in");
    assert_eq!(hands.button(MIDDLE, buttons::LEFT, false, 1, true), None);
    assert_eq!(hands.moved(BESIDE, true), None);
    assert_eq!(hands.scroll(BESIDE, (0.0, 1.0), true, ScrollPhase::None, true), None);
    assert_eq!(hands.scroll(MIDDLE, (0.0, 0.0), true, ScrollPhase::Changed, true), None, "fingers that rest");
    let scroll = WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 1.0, precise: true, phase: ScrollPhase::None };
    assert_eq!(hands.scroll(MIDDLE, (0.0, 1.0), true, ScrollPhase::None, true), Some(scroll));
}

#[test]
fn a_drag_may_leave_the_picture_and_stays_at_its_edge() {
    let mut hands = Hands::default();
    assert_eq!(hands.button(MIDDLE, buttons::LEFT, true, 2, true), Some(pointer(0.5, 0.5, 1, 2)));
    assert_eq!(hands.moved(BESIDE, true), Some(pointer(1.0, 0.0, 1, 0)));
    assert_eq!(hands.button(BESIDE, buttons::RIGHT, true, 1, true), None, "another press does not begin there");
    assert_eq!(hands.button(BESIDE, buttons::LEFT, false, 2, true), Some(pointer(1.0, 0.0, 0, 2)));
}

#[test]
fn a_window_that_takes_nothing_gets_nothing_but_releases() {
    let mut hands = Hands::default();
    hands.button(MIDDLE, buttons::LEFT, true, 1, true);
    assert_eq!(hands.moved(MIDDLE, false), None);
    assert_eq!(hands.button(MIDDLE, buttons::RIGHT, true, 1, false), None);
    assert_eq!(hands.scroll(MIDDLE, (1.0, 1.0), false, ScrollPhase::Began, false), None);
    assert_eq!(hands.button(MIDDLE, buttons::LEFT, false, 1, false), Some(pointer(0.5, 0.5, 0, 1)));
}

#[test]
fn a_menu_that_opens_keeps_the_button_that_opened_it_but_no_key() {
    let mut hands = Hands::default();
    hands.modifier(SHIFT_KEY, true, SHIFT, true);
    hands.key(A, true, SHIFT, true);
    hands.key(ESCAPE, true, 0, true);
    hands.button(MIDDLE, buttons::LEFT, true, 1, true);
    let menu = Some(Control::ViewOnly(ViewOnly::Menu));
    assert_eq!(hands.let_go(menu), [key(A, false, 0), key(SHIFT_KEY, false, 0)]);
    assert_eq!(hands.key(ESCAPE, false, 0, true), Some(key(ESCAPE, false, 0)));
    let dialog = Some(Control::ViewOnly(ViewOnly::Dialog));
    assert_eq!(hands.let_go(dialog), [pointer(0.5, 0.5, 0, 1)]);
}

#[test]
fn the_click_that_brings_a_window_back_is_held_on_to_and_no_key_is() {
    let mut hands = Hands::default();
    hands.key(ESCAPE, true, 0, true);
    let behind = Some(Control::ViewOnly(ViewOnly::Behind));
    assert_eq!(hands.let_go(behind), [key(ESCAPE, false, 0)]);
    assert_eq!(hands.button(MIDDLE, buttons::LEFT, true, 1, true), Some(pointer(0.5, 0.5, 1, 1)));
    assert_eq!(hands.let_go(Some(Control::Allowed)), [], "the window has come forward in mid-click");
    assert_eq!(hands.button(MIDDLE, buttons::LEFT, false, 1, true), Some(pointer(0.5, 0.5, 0, 1)));
}

#[test]
fn a_gesture_ends_once_where_it_went_whatever_is_taken_then() {
    let mut hands = Hands::default();
    let scroll = |dy, phase| WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy, precise: true, phase };
    assert_eq!(hands.scroll(MIDDLE, (0.0, 0.0), true, ScrollPhase::Ended, true), None, "none began");
    let may_begin = hands.scroll(MIDDLE, (0.0, 0.0), true, ScrollPhase::MayBegin, true);
    assert_eq!(may_begin, Some(scroll(0.0, ScrollPhase::MayBegin)), "it stops the momentum on the host");
    let began = hands.scroll(MIDDLE, (0.0, 2.0), true, ScrollPhase::Began, true);
    assert_eq!(began, Some(scroll(2.0, ScrollPhase::Began)));
    assert_eq!(hands.scroll(BESIDE, (0.0, 2.0), true, ScrollPhase::Changed, true), None);
    let ended = hands.scroll(BESIDE, (0.0, 5.0), true, ScrollPhase::Ended, false);
    assert_eq!(ended, Some(scroll(0.0, ScrollPhase::Ended)));
    assert_eq!(hands.scroll(MIDDLE, (0.0, 0.0), true, ScrollPhase::Cancelled, true), None, "it ended once");
}

#[test]
fn letting_go_ends_a_gesture() {
    let mut hands = Hands::default();
    hands.scroll(MIDDLE, (0.0, 2.0), true, ScrollPhase::Began, true);
    assert_eq!(hands.let_go(Some(Control::ViewOnly(ViewOnly::Behind))), [], "it still takes the pointer");
    let phase = ScrollPhase::Cancelled;
    let cancelled = WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 0.0, precise: true, phase };
    assert_eq!(hands.let_go(None), [cancelled]);
    assert_eq!(hands.let_go(None), []);
}

#[test]
fn a_view_that_has_ended_holds_nothing() {
    let mut hands = Hands::default();
    hands.key(A, true, 0, true);
    hands.button(MIDDLE, buttons::LEFT, true, 1, true);
    hands.forget();
    assert_eq!(hands.let_go(None), []);
}
