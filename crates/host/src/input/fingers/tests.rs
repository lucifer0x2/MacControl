use super::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Writes down what would have been posted.
#[derive(Clone, Default)]
pub struct Recorder {
    pub acts: Rc<RefCell<Vec<Act>>>,
    /// Where the pointer is, if something else has moved it.
    pub elsewhere: Rc<Cell<Option<Point>>>,
}

impl Recorder {
    pub fn take(&self) -> Vec<Act> {
        std::mem::take(&mut self.acts.borrow_mut())
    }
}

impl Post for Recorder {
    fn post(&mut self, act: &Act) {
        if let Act::Move { at, .. } | Act::Button { at, .. } = act {
            self.elsewhere.set(Some(*at));
        }
        self.acts.borrow_mut().push(*act);
    }
    fn pointer(&self) -> Point {
        self.elsewhere.get().unwrap_or(Point { x: 0.0, y: 0.0 })
    }
}

pub fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

#[test]
fn the_keys_held_are_those_pressed_and_not_released() {
    let mut held = Vec::new();
    // Command, then C, which repeats; Shift comes and goes.
    for (code, down) in [(55, true), (8, true), (8, true), (56, true), (56, false)] {
        note_key(&mut held, code, down);
    }
    assert_eq!(held, [55, 8]);
    note_key(&mut held, 3, false);
    note_key(&mut held, 55, false);
    assert_eq!(held, [8]);
}

#[test]
fn moves_are_drags_while_a_button_is_held() {
    let recorder = Recorder::default();
    let mut fingers = Fingers::new(recorder.clone());
    fingers.pointer(point(10.0, 20.0), 0, 0);
    fingers.pointer(point(10.0, 20.0), buttons::LEFT, 0);
    fingers.pointer(point(13.5, 18.0), buttons::LEFT, 0);
    fingers.pointer(point(13.5, 18.0), buttons::RIGHT, 2);
    let (at, then) = (point(10.0, 20.0), point(13.5, 18.0));
    let button = |button, down, at, by, clicks| Act::Button { button, down, at, by, clicks };
    assert_eq!(
        recorder.take(),
        [
            Act::Move { at, by: (10, 20), held: None },
            button(Button::Left, true, at, (0, 0), 1),
            Act::Move { at: then, by: (3, -2), held: Some(Button::Left) },
            button(Button::Left, false, then, (0, 0), 2),
            button(Button::Right, true, then, (0, 0), 2),
        ]
    );
    assert_eq!(fingers.buttons(), buttons::RIGHT);
}

#[test]
fn scrolling_at_a_place_takes_the_pointer_there_if_it_is_not() {
    let recorder = Recorder::default();
    let mut fingers = Fingers::new(recorder.clone());
    let at = point(50.0, 60.0);
    let scroll = Act::Scroll { at: Some(at), dx: 0.0, dy: 3.0, precise: true, phase: ScrollPhase::None };
    fingers.scroll_at(at, 0.0, 3.0, true, ScrollPhase::None);
    fingers.scroll_at(at, 0.0, 3.0, true, ScrollPhase::None);
    assert_eq!(recorder.take(), [Act::Move { at, by: (50, 60), held: None }, scroll, scroll]);
    recorder.elsewhere.set(Some(point(900.0, 60.0))); // the host's own mouse
    fingers.scroll_at(at, 0.0, 3.0, true, ScrollPhase::None);
    assert_eq!(recorder.take(), [Act::Move { at, by: (0, 0), held: None }, scroll]);
    assert!(!fingers.is_scrolling(), "a wheel has no gestures");
}

#[test]
fn a_gesture_ends_once_where_it_went_last() {
    let recorder = Recorder::default();
    let mut fingers = Fingers::new(recorder.clone());
    let (at, later) = (point(50.0, 60.0), point(70.0, 60.0));
    let scroll = |at, dy, phase| Act::Scroll { at: Some(at), dx: 0.0, dy, precise: true, phase };
    fingers.scroll_at(at, 0.0, 3.0, true, ScrollPhase::Began);
    fingers.scroll_at(later, 0.0, 4.0, true, ScrollPhase::Changed);
    fingers.scroll_at(later, 0.0, 9.0, true, ScrollPhase::Ended);
    fingers.end_scroll(ScrollPhase::Cancelled);
    let acts: Vec<Act> = recorder.take().into_iter().filter(|act| matches!(act, Act::Scroll { .. })).collect();
    let ended = scroll(later, 0.0, ScrollPhase::Ended);
    assert_eq!(acts, [scroll(at, 3.0, ScrollPhase::Began), scroll(later, 4.0, ScrollPhase::Changed), ended]);
    assert!(ended.lets_go() && !fingers.is_scrolling());
}

#[test]
fn a_gesture_whose_beginning_was_refused_begins_later() {
    let recorder = Recorder::default();
    let mut fingers = Fingers::new(recorder.clone());
    let at = point(0.0, 0.0);
    fingers.scroll_at(at, 0.0, 1.0, true, ScrollPhase::Changed);
    fingers.scroll_at(at, 0.0, 1.0, true, ScrollPhase::Changed);
    fingers.scroll_at(at, 0.0, 0.0, true, ScrollPhase::Cancelled);
    let phases: Vec<ScrollPhase> = recorder
        .take()
        .into_iter()
        .filter_map(|act| if let Act::Scroll { phase, .. } = act { Some(phase) } else { None })
        .collect();
    assert_eq!(phases, [ScrollPhase::Began, ScrollPhase::Changed, ScrollPhase::Cancelled]);
}

#[test]
fn only_what_lets_go_lets_go() {
    let at = point(1.0, 1.0);
    let button = |down| Act::Button { button: Button::Left, down, at, by: (0, 0), clicks: 1 };
    assert!(Act::Key { code: 1, down: false, flags: 0 }.lets_go() && button(false).lets_go());
    assert!(!Act::Key { code: 1, down: true, flags: 0 }.lets_go() && !button(true).lets_go());
    assert!(!Act::Move { at, by: (0, 0), held: None }.lets_go());
    assert!(!Act::Scroll { at: None, dx: 0.0, dy: 1.0, precise: false, phase: ScrollPhase::None }.lets_go());
}
