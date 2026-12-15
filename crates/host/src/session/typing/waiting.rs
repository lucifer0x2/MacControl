//! What the input thread has not done yet. It keeps its order, but two things
//! that follow each other over a window become one: where the pointer was in
//! between is of no use once it has gone on, and scrolling twice is scrolling
//! further.

use super::{Event, Happened, Typed};
use macremote_proto::{ScrollPhase, ViewKey, WindowEvent, WindowInput};
use std::collections::VecDeque;

#[derive(Default)]
pub struct Waiting {
    queue: VecDeque<Typed>,
    /// What the last of the queue can be made one with.
    ends_with: Option<Joins>,
    /// The buttons of the last pointer event, also of one that is gone.
    buttons: Option<(ViewKey, u8)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Joins {
    /// A pointer event that leaves the buttons as they were.
    Move,
    /// Scrolling that goes on, not where a gesture begins or ends.
    Scroll { precise: bool, phase: ScrollPhase },
}

impl Waiting {
    pub fn push(&mut self, typed: Typed) {
        let joins = self.joins(&typed);
        if joins.is_some() && joins == self.ends_with {
            if let (Some(Typed::Event(last)), Typed::Event(new)) = (self.queue.back_mut(), &typed) {
                if (last.view, last.stretch) == (new.view, new.stretch) {
                    let before = std::mem::replace(last, *new);
                    add_scrolling(&mut last.event, &before.event);
                    return;
                }
            }
        }
        self.ends_with = joins;
        self.queue.push_back(typed);
    }

    pub fn pop(&mut self) -> Option<Typed> {
        self.queue.pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    fn joins(&mut self, typed: &Typed) -> Option<Joins> {
        let Typed::Event(Happened { view, event: Event::Window(WindowInput { event, .. }), .. }) = typed else {
            return None;
        };
        match *event {
            WindowEvent::Pointer { buttons, clicks, .. } => {
                let as_before = self.buttons.replace((*view, buttons)) == Some((*view, buttons));
                (as_before && clicks == 0).then_some(Joins::Move)
            }
            WindowEvent::Scroll { precise, phase, .. } => phase.goes_on().then_some(Joins::Scroll { precise, phase }),
            WindowEvent::Key { .. } => None,
        }
    }
}

/// Makes `event` scroll by what `before` would have, too. Nothing if they are
/// moves.
fn add_scrolling(event: &mut Event, before: &Event) {
    let (Event::Window(event), Event::Window(before)) = (event, before) else { return };
    if let (WindowEvent::Scroll { dx, dy, .. }, WindowEvent::Scroll { dx: x, dy: y, .. }) =
        (&mut event.event, before.event)
    {
        (*dx, *dy) = (*dx + x, *dy + y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::buttons::{LEFT, RIGHT};
    use macremote_proto::InputEvent;
    use std::time::Instant;

    const WINDOW: ViewKey = ViewKey { view: 1, generation: 1 };

    fn happened(view: ViewKey, stretch: u64, event: WindowEvent) -> Typed {
        let event = Event::Window(WindowInput { geometry: 0, event });
        Typed::Event(Happened { stretch, view, event, at: Instant::now() })
    }

    fn pointer(x: u8, buttons: u8, clicks: u8) -> WindowEvent {
        WindowEvent::Pointer { x: f32::from(x), y: 0.0, buttons, clicks }
    }

    /// Where the pointer events that are left point to, and -1 for any other.
    fn left(mut waiting: Waiting) -> Vec<i32> {
        std::iter::from_fn(|| waiting.pop())
            .map(|typed| match typed {
                Typed::Event(Happened { event: Event::Window(input), .. }) => match input.event {
                    WindowEvent::Pointer { x, .. } => x as i32,
                    _ => -1,
                },
                _ => -1,
            })
            .collect()
    }

    fn all(events: impl IntoIterator<Item = WindowEvent>) -> Vec<i32> {
        let mut waiting = Waiting::default();
        events.into_iter().for_each(|event| waiting.push(happened(WINDOW, 0, event)));
        left(waiting)
    }

    #[test]
    fn of_moves_that_follow_each_other_the_last_is_left() {
        assert_eq!(all((0..100).map(|x| pointer(x, 0, 0))), [0, 99], "the first may have let go of a button");
        assert_eq!(all((0..5).map(|x| pointer(x, LEFT, 0))), [0, 4], "a drag too");
    }

    #[test]
    fn everything_else_stays_where_it_was() {
        let key = WindowEvent::Key { code: 1, down: true, flags: 0 };
        let scroll = WindowEvent::Scroll { x: 0.0, y: 0.0, dx: 0.0, dy: 1.0, precise: true, phase: ScrollPhase::None };
        let events = [
            pointer(0, 0, 0),
            pointer(1, 0, 0),
            pointer(2, LEFT, 1), // a press
            pointer(3, LEFT, 0),
            pointer(4, LEFT, 0),
            pointer(5, 0, 1), // and its release
            pointer(6, 0, 0),
            key,
            pointer(7, 0, 0),
            pointer(8, 0, 0),
            scroll,
            scroll,
            pointer(9, RIGHT, 0), // a press that does not say so
            pointer(10, RIGHT, 2),
            pointer(11, RIGHT, 0),
        ];
        assert_eq!(all(events), [0, 1, 2, 4, 5, 6, -1, 8, -1, 9, 10, 11], "two scrolls are one");
    }

    #[test]
    fn scrolling_is_added_up_at_the_newest_place_and_precise_apart_from_lines() {
        let mut waiting = Waiting::default();
        let scroll =
            |x: f32, dy, precise| WindowEvent::Scroll { x, y: 0.0, dx: 1.0, dy, precise, phase: ScrollPhase::None };
        for (x, dy, precise) in [(0.1, 3.0, true), (0.2, 4.0, true), (0.3, -1.0, true), (0.4, 2.0, false)] {
            waiting.push(happened(WINDOW, 0, scroll(x, dy, precise)));
        }
        waiting.push(happened(WINDOW, 0, pointer(5, 0, 0)));
        waiting.push(happened(WINDOW, 0, scroll(0.5, 7.0, false)));
        let mut scrolls = Vec::new();
        while let Some(typed) = waiting.pop() {
            let Typed::Event(Happened { event: Event::Window(input), .. }) = typed else { continue };
            if let WindowEvent::Scroll { x, dx, dy, precise, .. } = input.event {
                scrolls.push((x, dx, dy, precise));
            }
        }
        assert_eq!(scrolls, [(0.3, 3.0, 6.0, true), (0.4, 1.0, 2.0, false), (0.5, 1.0, 7.0, false)]);
    }

    #[test]
    fn a_gesture_begins_and_ends_by_itself() {
        let mut waiting = Waiting::default();
        let phases = [
            ScrollPhase::Began,
            ScrollPhase::Changed,
            ScrollPhase::Changed,
            ScrollPhase::Changed,
            ScrollPhase::Ended,
            ScrollPhase::MayBegin,
            ScrollPhase::Cancelled,
            ScrollPhase::None,
        ];
        for phase in phases {
            let event = WindowEvent::Scroll { x: 0.0, y: 0.0, dx: 0.0, dy: 1.0, precise: true, phase };
            waiting.push(happened(WINDOW, 0, event));
        }
        let mut left = Vec::new();
        while let Some(Typed::Event(Happened { event: Event::Window(input), .. })) = waiting.pop() {
            if let WindowEvent::Scroll { dy, phase, .. } = input.event {
                left.push((phase, dy));
            }
        }
        let expected = [
            (ScrollPhase::Began, 1.0),
            (ScrollPhase::Changed, 3.0),
            (ScrollPhase::Ended, 1.0),
            (ScrollPhase::MayBegin, 1.0),
            (ScrollPhase::Cancelled, 1.0),
            (ScrollPhase::None, 1.0),
        ];
        assert_eq!(left, expected);
    }

    #[test]
    fn moves_are_not_merged_across_views_or_stretches() {
        let mut waiting = Waiting::default();
        let other = ViewKey { generation: 2, ..WINDOW };
        for (x, view, stretch) in [(0, WINDOW, 0), (1, WINDOW, 0), (2, WINDOW, 1), (3, other, 1), (4, other, 1)] {
            waiting.push(happened(view, stretch, pointer(x, 0, 0)));
        }
        assert_eq!(left(waiting), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_desktop_gets_every_move() {
        let mut waiting = Waiting::default();
        for x in 0..10 {
            let event = InputEvent::Pointer { x: x as f32, y: 0.0, buttons: 0, clicks: 0 };
            let event = Event::Desktop(event);
            waiting.push(Typed::Event(Happened { stretch: 0, view: WINDOW, event, at: Instant::now() }));
        }
        assert_eq!(left(waiting).len(), 10);
    }
}
