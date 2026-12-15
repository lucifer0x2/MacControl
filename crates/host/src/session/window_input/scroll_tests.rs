//! Gestures of scrolling: where they begin and that they end.

use super::tests::start;
use super::*;
use crate::input::fingers::tests::Recorder;
use crate::input::fingers::Act;
use crate::window::fake::{World, LETTER};

fn scroll(phase: ScrollPhase, dy: f32) -> WindowInput {
    WindowInput { geometry: 4, event: WindowEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy, precise: true, phase } }
}

/// The scrolling that was posted, by phase and distance.
fn scrolled(recorder: &Recorder) -> Vec<(ScrollPhase, f32)> {
    let acts = recorder.take().into_iter();
    acts.filter_map(|act| if let Act::Scroll { phase, dy, .. } = act { Some((phase, dy)) } else { None }).collect()
}

#[test]
fn a_gesture_that_begins_on_a_covered_window_brings_it_to_the_front() {
    let (mut hands, recorder, _) = start();
    hands.desktop.change(World::cover);
    for (phase, dy) in [(ScrollPhase::Began, 2.0), (ScrollPhase::Changed, 5.0), (ScrollPhase::Ended, 0.0)] {
        hands.act(scroll(phase, dy));
    }
    let expected = [(ScrollPhase::Began, 2.0), (ScrollPhase::Changed, 5.0), (ScrollPhase::Ended, 0.0)];
    assert_eq!(scrolled(&recorder), expected);
    assert_eq!(*hands.desktop.raised.borrow(), [LETTER]);
}

#[test]
fn a_gesture_that_goes_on_is_only_checked_and_begins_once_it_may() {
    let (mut hands, recorder, _) = start();
    hands.desktop.raising = (0, |_, _| {});
    hands.desktop.change(World::cover);
    hands.act(scroll(ScrollPhase::Began, 2.0));
    hands.act(scroll(ScrollPhase::Changed, 3.0));
    hands.act(scroll(ScrollPhase::MayBegin, 0.0));
    assert_eq!(scrolled(&recorder), []);
    assert_eq!(hands.desktop.raised.borrow().len(), 1, "only the beginning tries");
    hands.desktop.change(|world| world.close(9)); // what covered it
    hands.act(scroll(ScrollPhase::Changed, 4.0));
    hands.act(scroll(ScrollPhase::Cancelled, 0.0));
    assert_eq!(scrolled(&recorder), [(ScrollPhase::Began, 4.0), (ScrollPhase::Cancelled, 0.0)]);
}

#[test]
fn the_end_of_a_gesture_is_a_release() {
    let (mut hands, recorder, _) = start();
    hands.act(scroll(ScrollPhase::Began, 2.0));
    hands.desktop.change(|world| world.windows.clear());
    hands.too_late(scroll(ScrollPhase::Changed, 3.0));
    hands.too_late(scroll(ScrollPhase::Ended, 0.0));
    hands.act(scroll(ScrollPhase::Ended, 0.0));
    assert_eq!(scrolled(&recorder), [(ScrollPhase::Began, 2.0), (ScrollPhase::Ended, 0.0)], "once, late or not");
}

#[test]
fn letting_go_ends_a_gesture() {
    let (mut hands, recorder, _) = start();
    hands.act(scroll(ScrollPhase::Began, 2.0));
    hands.let_go();
    hands.let_go();
    assert_eq!(scrolled(&recorder), [(ScrollPhase::Began, 2.0), (ScrollPhase::Cancelled, 0.0)]);
}
