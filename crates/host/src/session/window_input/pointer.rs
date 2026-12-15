//! The pointer over the window: clicks, drags and scrolling.

use super::{in_points, Geometry, Moment, OneWindow, AT_MOST};
use crate::input::fingers::Post;
use crate::window::aim::{self, Target};
use crate::window::{Desktop, Point, Rect, Refusal, Size};
use macremote_proto::ScrollPhase;
use std::time::Duration;

/// What the positions of a drag count in: the window as it was in the geometry
/// that they name.
pub(super) struct Frame {
    geometry: u32,
    place: Rect,
}

impl Frame {
    pub fn none() -> Frame {
        Frame { geometry: 0, place: Rect::new(0.0, 0.0, 0.0, 0.0) }
    }
}

impl<D: Desktop, P: Post> OneWindow<D, P> {
    /// `buttons` are those held after the event.
    pub(super) fn pointer(
        &mut self,
        geometry: u32,
        (x, y): (f32, f32),
        buttons: u8,
        clicks: u8,
        moment: Moment,
    ) -> Result<(), Refusal> {
        self.ignored &= buttons;
        let held = self.fingers.buttons();
        let kept = held & buttons;
        let pressed = buttons & !held & !self.ignored;
        if kept != held {
            let at = self.dragged_to(geometry, (x, y)).unwrap_or(self.fingers.at());
            self.fingers.pointer(at, kept, clicks);
        }
        if pressed != 0 {
            let spot = match self.press(geometry, (x, y), clicks, moment.until) {
                Ok(spot) => spot,
                Err(refusal) => {
                    self.lost_click(pressed, clicks, moment.at, refusal);
                    return Err(refusal);
                }
            };
            if kept == 0 {
                self.frame = Frame { geometry, place: spot.window };
            }
            self.fingers.pointer(spot.at, kept | pressed, clicks);
            self.tail.ends();
            self.clicked = Some(self.desktop.now());
        } else if kept == held && held != 0 {
            let at = self.dragged_to(geometry, (x, y))?;
            self.fingers.pointer(at, held, 0);
        } else if buttons == 0 && held == 0 && is_inside(x, y) {
            let spot = aim::pointer(&self.target()?, geometry, x, y, &self.desktop)?;
            self.fingers.pointer(spot.at, 0, 0);
        }
        Ok(())
    }

    /// A press comes with a click count. Without one it is the rest of a drag
    /// that began before this view had the focus.
    fn press(&self, geometry: u32, (x, y): (f32, f32), clicks: u8, until: Duration) -> Result<aim::Spot, Refusal> {
        if clicks == 0 || !is_inside(x, y) {
            return Err(Refusal::Nonsense);
        }
        // It may have changed while it waited.
        self.waiting(until, || aim::press(&self.target()?, geometry, x, y, &self.desktop))
    }

    /// `pressed` are the buttons that went down with it. What is typed next was
    /// meant for where it went.
    fn lost_click(&mut self, pressed: u8, clicks: u8, at: Duration, why: Refusal) {
        self.ignored |= pressed;
        if clicks > 0 && !matches!(why, Refusal::Nonsense | Refusal::Unwanted) {
            self.tail.begins_after_click(at, why);
        }
    }

    /// Scrolling that begins brings a covered window to the front, as a press
    /// does; what goes on with a gesture is only checked. Its end is a release.
    pub(super) fn scroll(
        &mut self,
        geometry: u32,
        (x, y): (f32, f32),
        by: (f32, f32),
        precise: bool,
        phase: ScrollPhase,
        moment: Moment,
    ) -> Result<(), Refusal> {
        if phase.ends() {
            self.fingers.end_scroll(phase);
            return Ok(());
        }
        let at = if self.fingers.buttons() != 0 {
            self.dragged_to(geometry, (x, y))?
        } else if !is_inside(x, y) {
            return Err(Refusal::Nonsense);
        } else if matches!(phase, ScrollPhase::Began | ScrollPhase::None) {
            // It may have changed while it waited.
            self.waiting(moment.until, || aim::press(&self.target()?, geometry, x, y, &self.desktop))?.at
        } else {
            aim::pointer(&self.target()?, geometry, x, y, &self.desktop)?.at
        };
        self.fingers.scroll_at(at, by.0, by.1, precise, phase);
        Ok(())
    }

    /// A drag goes on when the size changes, as it may be what changes it. Its
    /// position then counts in the picture that the user saw.
    fn dragged_to(&mut self, geometry: u32, (x, y): (f32, f32)) -> Result<Point, Refusal> {
        let size = in_points(self.geometry.size_of(geometry).ok_or(Refusal::Stale)?);
        if geometry != self.frame.geometry {
            // It may stand elsewhere with that size, as when its left edge is
            // dragged. Looked up only once for each: dragged by the title bar it
            // follows the pointer, and would run away from it.
            let place = aim::place(&self.window, &self.desktop)?;
            if place.size().is_about(size) {
                self.frame = Frame { geometry, place };
            }
        }
        let Size { width, height } = size;
        aim::drag(&self.window, Rect { width, height, ..self.frame.place }, x, y, &self.desktop)
    }

    /// One that has waited for too long. What it lets go of is let go.
    pub(super) fn late_pointer(&mut self, geometry: u32, (x, y): (f32, f32), buttons: u8, clicks: u8) {
        self.desktop.allow(&self.wanted, AT_MOST);
        let held = self.fingers.buttons();
        if held & !buttons != 0 {
            // Where the user let go, for which no app has to be asked.
            // The drags on the way there were too late as well.
            if let Ok(at) = self.dragged_to(geometry, (x, y)) {
                self.fingers.pointer(at, held, 0);
            }
            self.fingers.pointer(self.fingers.at(), held & buttons, clicks);
        }
        // A press among them, and the drag that follows it.
        self.ignored &= buttons;
        let pressed = buttons & !held & !self.ignored;
        if pressed != 0 {
            let at = self.happened.take().map_or(self.desktop.now(), |moment| moment.at);
            self.lost_click(pressed, clicks, at, Refusal::NoAnswer);
        }
    }

    pub(super) fn target(&self) -> Result<Target, Refusal> {
        let Geometry { number, points } = self.geometry.get().ok_or(Refusal::Stale)?;
        Ok(Target { identity: self.window, geometry: number, size: in_points(points) })
    }
}

fn is_inside(x: f32, y: f32) -> bool {
    (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)
}
