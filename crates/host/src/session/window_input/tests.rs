use super::*;
use crate::input::fingers::tests::{point, Recorder};
use crate::input::fingers::{Act, Button};
use crate::window::fake::{identity, Fake, World, DRAFT, EDITOR, LETTER, OTHER};
use macremote_proto::buttons::{LEFT, RIGHT};
use macremote_proto::Control;
use std::sync::mpsc::{self, Receiver};

pub const COMMAND: u32 = 0x10_0000;
pub const COMMAND_KEY: u16 = 55;
pub const S: u16 = 1;
pub const A: u16 = 0;

pub type TestHands = OneWindow<Fake, Recorder>;

/// Hands for the letter, which is in front, and what they post and report.
pub fn start() -> (TestHands, Recorder, Receiver<Report>) {
    let geometry = Arc::new(CurrentGeometry::default());
    geometry.set(Geometry { number: 4, points: macremote_proto::Size::new(400, 300).unwrap() });
    let (reports, reported) = mpsc::channel();
    let (recorder, fake) = (Recorder::default(), Fake::new(World::new()));
    let reports = Box::new(move |report| _ = reports.send(report));
    (OneWindow::new(identity(LETTER), geometry, reports, fake, recorder.clone()), recorder, reported)
}

pub fn key(hands: &mut TestHands, code: u16, down: bool, flags: u32) {
    hands.act(WindowInput { geometry: 4, event: WindowEvent::Key { code, down, flags } });
}

pub fn pointer(hands: &mut TestHands, x: f32, y: f32, buttons: u8, clicks: u8) {
    hands.act(WindowInput { geometry: 4, event: WindowEvent::Pointer { x, y, buttons, clicks } });
}

pub fn scroll(hands: &mut TestHands, x: f32, y: f32) {
    let event = WindowEvent::Scroll { x, y, dx: 0.0, dy: 5.0, precise: true, phase: ScrollPhase::None };
    hands.act(WindowInput { geometry: 4, event });
}

fn typed(code: u16, down: bool, flags: u32) -> Act {
    Act::Key { code, down, flags }
}

/// Only what was done where, without how far the pointer came.
#[derive(Debug, PartialEq)]
pub enum Did {
    Move(f64, f64),
    Drag(f64, f64),
    Down(Button, f64, f64),
    Up(Button, f64, f64),
    Scroll(f64, f64),
}

pub fn did(recorder: &Recorder) -> Vec<Did> {
    let acts = recorder.take().into_iter().map(|act| match act {
        Act::Move { at, held: None, .. } => Did::Move(at.x, at.y),
        Act::Move { at, .. } => Did::Drag(at.x, at.y),
        Act::Button { button, down: true, at, .. } => Did::Down(button, at.x, at.y),
        Act::Button { button, at, .. } => Did::Up(button, at.x, at.y),
        Act::Scroll { at: Some(at), .. } => Did::Scroll(at.x, at.y),
        other => panic!("{other:?}"),
    });
    acts.collect()
}

#[test]
fn a_shortcut_whose_halves_come_together_and_a_key_that_repeats_are_typed() {
    let (mut hands, recorder, _) = start();
    for (code, down, flags) in
        [(COMMAND_KEY, true, COMMAND), (S, true, COMMAND), (S, false, COMMAND), (COMMAND_KEY, false, 0)]
    {
        key(&mut hands, code, down, flags);
    }
    let shortcut = [
        typed(COMMAND_KEY, true, COMMAND),
        typed(S, true, COMMAND),
        typed(S, false, COMMAND),
        typed(COMMAND_KEY, false, 0),
    ];
    assert_eq!(recorder.take(), shortcut);
    for down in [true, true, true, false] {
        key(&mut hands, A, down, 0);
    }
    assert_eq!(recorder.take(), [true, true, true, false].map(|down| typed(A, down, 0)));
}

#[test]
fn a_refused_key_is_not_let_go_either_and_takes_its_modifiers_up() {
    let (mut hands, recorder, _) = start();
    key(&mut hands, COMMAND_KEY, true, COMMAND);
    recorder.take();
    hands.desktop.change(|world| world.keyboard = Some(OTHER));
    key(&mut hands, S, true, COMMAND);
    assert_eq!(recorder.take(), [typed(COMMAND_KEY, false, 0)], "or it stays down in the other app");
    key(&mut hands, S, false, COMMAND);
    key(&mut hands, COMMAND_KEY, false, 0);
    assert_eq!(recorder.take(), [], "neither went down");
    // The user still holds Command when the window has the keyboard again, and
    // has seen that nothing was saved.
    hands.desktop.change(|world| world.keyboard = Some(EDITOR));
    hands.desktop.pass(std::time::Duration::from_secs(1));
    key(&mut hands, S, true, COMMAND);
    key(&mut hands, S, false, COMMAND);
    assert_eq!(recorder.take(), [typed(S, true, COMMAND), typed(S, false, COMMAND)]);
}

#[test]
fn a_key_that_is_held_is_let_go_whoever_has_the_keyboard_then() {
    let (mut hands, recorder, _) = start();
    key(&mut hands, A, true, 0);
    hands.desktop.change(|world| world.raise(DRAFT));
    key(&mut hands, A, false, 0);
    assert_eq!(recorder.take(), [typed(A, true, 0), typed(A, false, 0)]);
}

#[test]
fn keys_do_not_care_about_the_size_of_the_picture_and_the_pointer_does() {
    let (mut hands, recorder, _) = start();
    hands.act(WindowInput { geometry: 3, event: WindowEvent::Key { code: A, down: true, flags: 0 } });
    assert_eq!(recorder.take(), [typed(A, true, 0)]);
    let old = WindowEvent::Pointer { x: 0.5, y: 0.5, buttons: 0, clicks: 0 };
    hands.act(WindowInput { geometry: 3, event: old });
    hands.desktop.change(|world| world.window(LETTER).bounds.width = 500.0);
    hands.act(WindowInput { geometry: 4, event: old });
    let unknown = OneWindow { geometry: Arc::default(), ..start().0 }.target();
    assert_eq!((recorder.take(), unknown), (vec![], Err(Refusal::Stale)));
}

#[test]
fn clicks_drags_and_scrolling_go_to_their_place_in_the_window() {
    let (mut hands, recorder, _) = start();
    pointer(&mut hands, 0.0, 0.0, 0, 0);
    pointer(&mut hands, 0.0, 0.0, LEFT, 1);
    pointer(&mut hands, 1.0, 1.0, LEFT, 0);
    pointer(&mut hands, 1.0, 1.0, 0, 1);
    scroll(&mut hands, 0.0, 1.0);
    assert_eq!(
        did(&recorder),
        [
            Did::Move(100.0, 100.0),
            Did::Down(Button::Left, 100.0, 100.0),
            Did::Drag(499.0, 399.0),
            Did::Up(Button::Left, 499.0, 399.0),
            Did::Move(100.0, 399.0),
            Did::Scroll(100.0, 399.0),
        ]
    );
}

#[test]
fn outside_the_window_there_is_only_the_rest_of_a_drag() {
    let (mut hands, recorder, _) = start();
    for (x, y) in [(-0.1, 0.5), (0.5, 1.01), (f32::NAN, 0.5), (0.5, f32::INFINITY)] {
        pointer(&mut hands, x, y, 0, 0);
        pointer(&mut hands, x, y, LEFT, 1);
        pointer(&mut hands, x, y, 0, 1);
        scroll(&mut hands, x, y);
    }
    assert_eq!(did(&recorder), []);
    pointer(&mut hands, 0.5, 0.5, LEFT, 1);
    pointer(&mut hands, 3.0, -2.0, LEFT, 0);
    pointer(&mut hands, f32::NAN, 0.0, LEFT, 0);
    pointer(&mut hands, 9.0, 0.5, 0, 1);
    let up = Did::Up(Button::Left, 499.0, 249.5);
    assert_eq!(did(&recorder), [Did::Down(Button::Left, 299.5, 249.5), Did::Drag(499.0, 100.0), up]);
}

#[test]
fn a_refused_press_does_not_become_one_further_on() {
    let (mut hands, recorder, _) = start();
    hands.desktop.raising = (0, |_, _| {});
    hands.desktop.change(World::cover);
    pointer(&mut hands, 0.5, 0.5, LEFT, 1);
    hands.desktop.change(|world| world.close(9)); // what covered it
    pointer(&mut hands, 0.6, 0.6, LEFT, 0);
    pointer(&mut hands, 0.7, 0.7, 0, 1);
    assert_eq!(did(&recorder), [Did::Move(379.3, 309.3)].map(round), "no press, no drag and no release");
    pointer(&mut hands, 0.0, 0.0, LEFT, 1);
    assert_eq!(did(&recorder), [Did::Down(Button::Left, 100.0, 100.0)], "the next one counts again");
}

/// Positions are sent as `f32`.
fn round(did: Did) -> Did {
    match did {
        Did::Move(_, _) => Did::Move(100.0 + f64::from(0.7f32) * 399.0, 100.0 + f64::from(0.7f32) * 299.0),
        other => other,
    }
}

#[test]
fn the_rest_of_a_drag_from_before_the_focus_is_no_press() {
    let (mut hands, recorder, _) = start();
    hands.focus_gained();
    pointer(&mut hands, 0.5, 0.5, LEFT, 0);
    pointer(&mut hands, 0.6, 0.5, LEFT, 0);
    pointer(&mut hands, 0.6, 0.5, LEFT | RIGHT, 1);
    let only_the_right = [Did::Down(Button::Right, 100.0 + f64::from(0.6f32) * 399.0, 249.5)];
    assert_eq!(did(&recorder), only_the_right);
}

#[test]
fn a_press_brings_a_covered_window_to_the_front_and_goes_there() {
    let (mut hands, recorder, _) = start();
    hands.desktop.change(World::cover);
    pointer(&mut hands, 0.5, 0.5, 0, 0);
    assert_eq!(did(&recorder), [], "moving over it does not");
    pointer(&mut hands, 0.5, 0.5, LEFT, 1);
    assert_eq!(did(&recorder), [Did::Down(Button::Left, 299.5, 249.5)]);
    assert_eq!(*hands.desktop.raised.borrow(), [LETTER]);
}

#[test]
fn a_button_goes_up_where_the_drag_last_was_if_the_window_is_gone_or_covered() {
    for change in [World::cover, |world: &mut World| world.close(LETTER), |world: &mut World| world.locked = true] {
        let (mut hands, recorder, _) = start();
        pointer(&mut hands, 0.0, 0.0, LEFT, 1);
        hands.desktop.change(change);
        pointer(&mut hands, 0.5, 0.5, LEFT, 0);
        pointer(&mut hands, 0.5, 0.5, 0, 1);
        let (down, up) = (Did::Down(Button::Left, 100.0, 100.0), Did::Up(Button::Left, 100.0, 100.0));
        assert_eq!(did(&recorder), [down, up]);
    }
}

#[test]
fn a_window_that_is_dragged_about_does_not_run_away() {
    let (mut hands, recorder, _) = start();
    pointer(&mut hands, 0.0, 0.0, LEFT, 1);
    for step in 1..=3u8 {
        // The title bar follows the pointer; the picture does not move.
        pointer(&mut hands, f32::from(step) * 0.25, 0.0, LEFT, 0);
        hands.desktop.change(|world| world.window(LETTER).bounds.x = 100.0 + 399.0 * 0.25 * f64::from(step));
    }
    let steps = [1.0, 2.0, 3.0].map(|step| Did::Drag(100.0 + 399.0 * 0.25 * step, 100.0));
    assert_eq!(did(&recorder)[1..], steps);
}

#[test]
fn a_drag_goes_on_while_the_size_changes_and_counts_in_the_picture_the_user_saw() {
    let (mut hands, recorder, _) = start();
    let drag = |hands: &mut TestHands, geometry, x, buttons, clicks| {
        let event = WindowEvent::Pointer { x, y: 0.0, buttons, clicks };
        hands.act(WindowInput { geometry, event });
        did(&recorder)
    };
    assert_eq!(drag(&mut hands, 4, 1.0, LEFT, 1), [Did::Down(Button::Left, 499.0, 100.0)]);
    // The corner of the window follows the pointer.
    hands.desktop.change(|world| world.window(LETTER).bounds.width = 201.0);
    hands.geometry.set(Geometry { number: 5, points: macremote_proto::Size::new(201, 300).unwrap() });
    assert_eq!(drag(&mut hands, 5, 0.5, LEFT, 0), [Did::Drag(200.0, 100.0)]);
    assert_eq!(drag(&mut hands, 4, 0.25, LEFT, 0), [Did::Drag(199.75, 100.0)], "seen before it changed");
    assert_eq!(drag(&mut hands, 77, 0.25, LEFT, 0), [], "never said");
    assert_eq!(drag(&mut hands, 77, 0.25, 0, 1), [Did::Up(Button::Left, 199.75, 100.0)], "but it lets go");
}

#[test]
fn a_drag_of_the_left_edge_counts_from_where_the_window_is_with_its_new_size() {
    let (mut hands, recorder, _) = start();
    let drag = |hands: &mut TestHands, geometry, x, buttons, clicks| {
        hands.act(WindowInput { geometry, event: WindowEvent::Pointer { x, y: 0.0, buttons, clicks } });
        did(&recorder)
    };
    drag(&mut hands, 4, 0.0, LEFT, 1);
    // 100 points wider, and begins that much further to the left.
    hands.desktop.change(|world| {
        let bounds = &mut world.window(LETTER).bounds;
        (bounds.x, bounds.width) = (0.0, 501.0);
    });
    hands.geometry.set(Geometry { number: 5, points: macremote_proto::Size::new(501, 300).unwrap() });
    assert_eq!(drag(&mut hands, 5, 0.5, LEFT, 0), [Did::Drag(250.0, 100.0)]);
    // With that size it is moved by its title bar, as one that was tiled: the
    // place it counts from stays, or it would run away from the pointer.
    hands.desktop.change(|world| world.window(LETTER).bounds.x = 125.0);
    assert_eq!(drag(&mut hands, 5, 0.5, LEFT, 0), [Did::Drag(250.0, 100.0)]);
}

#[test]
fn a_release_that_is_too_late_goes_where_the_user_let_go_unless_that_is_covered() {
    for covered in [false, true] {
        let (mut hands, recorder, _) = start();
        pointer(&mut hands, 0.0, 0.0, LEFT, 1);
        recorder.take();
        if covered {
            hands.desktop.change(World::cover);
        }
        let late = |x, buttons, clicks| WindowEvent::Pointer { x, y: 0.0, buttons, clicks };
        hands.too_late(WindowInput { geometry: 4, event: late(0.5, LEFT, 0) });
        hands.too_late(WindowInput { geometry: 4, event: late(1.0, 0, 1) });
        let there = vec![Did::Drag(499.0, 100.0), Did::Up(Button::Left, 499.0, 100.0)];
        let here = vec![Did::Up(Button::Left, 100.0, 100.0)];
        assert_eq!(did(&recorder), if covered { here } else { there });
    }
}

#[test]
fn letting_go_releases_everything_once_and_where_it_is() {
    let (mut hands, recorder, _) = start();
    key(&mut hands, COMMAND_KEY, true, COMMAND);
    key(&mut hands, A, true, COMMAND);
    pointer(&mut hands, 0.0, 0.0, LEFT, 1);
    recorder.take();
    hands.desktop.change(|world| world.windows.clear());
    hands.let_go();
    let up = Act::Button { button: Button::Left, down: false, at: point(100.0, 100.0), by: (0, 0), clicks: 1 };
    assert_eq!(recorder.take(), [typed(A, false, 0), typed(COMMAND_KEY, false, 0), up]);
    hands.let_go();
    key(&mut hands, A, false, 0);
    pointer(&mut hands, 0.0, 0.0, 0, 1);
    assert_eq!(recorder.take(), []);
}

#[test]
fn gaining_the_focus_brings_the_window_to_the_front_for_the_keys() {
    let (mut hands, recorder, reported) = start();
    hands.desktop.change(|world| world.raise(DRAFT));
    hands.focus_gained();
    key(&mut hands, A, true, 0);
    assert_eq!(recorder.take(), [typed(A, true, 0)]);
    assert_eq!(reported.try_iter().collect::<Vec<_>>(), [Report::Control(Control::Allowed)]);
}
