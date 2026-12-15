//! How large the window is here and there. A size the host reports is taken on
//! here, and one the user gives the window here is asked of the host. Neither
//! may come back as if the other side had wanted it.

use macremote_proto::{Size, ViewKey};

/// Points of a window's content, width and height.
pub(super) type Extent = (f64, f64);

/// Less than this has no room for the title bar's buttons.
pub(super) const SMALLEST: Extent = (160.0, 100.0);
/// macOS rounds to whole points.
const SAME: f64 = 1.0;

#[derive(Default)]
pub(super) struct Fit {
    /// Which view the host last spoke of. Nobody answers the requests of an
    /// earlier one.
    view: Option<ViewKey>,
    /// The host's window, in its own points.
    remote: Option<Extent>,
    /// Points here for one there. Below 1 for a window too large for this screen.
    scale: f64,
    /// What the window has here, unless the user is changing it.
    settled: Extent,
    /// The request whose answer is still to come, and what it was for.
    asked: Option<(u32, Extent)>,
    requests: u32,
    /// The user holds the window's edge.
    held: bool,
    /// The host has said something that was not acted on.
    due: bool,
}

/// What follows from the user's resizing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Outcome {
    Nothing,
    /// The host's window is to have this size, and this is the request's number.
    Ask(u32, Size),
    /// The content here is to have this size.
    TakeOn(Extent),
}

impl Fit {
    /// The window has this size now, and that is not the user's doing.
    pub fn settled(&mut self, content: Extent) {
        self.settled = content;
    }

    /// The host says its window has this many points, in answer to the request
    /// given. `room` is the largest content this screen has place for. Returns
    /// what the content has to become.
    pub fn told(&mut self, view: ViewKey, points: Size, answered: Option<u32>, room: Extent) -> Option<Extent> {
        if self.view.replace(view) != Some(view) {
            (self.asked, self.due) = (None, true);
        }
        let points = (f64::from(points.width()), f64::from(points.height()));
        let asked = self.asked.filter(|(request, _)| answered >= Some(*request)).map(|(_, wanted)| wanted);
        let answers = asked.is_some();
        if answers {
            self.asked = None;
        }
        // Less than was asked for, as when the other screen has no more room or the
        // app will not grow: the window here keeps the size the user gave it, and
        // the picture is fitted into it in its own shape.
        if asked.is_some_and(|wanted| fell_short(points, wanted)) {
            (self.remote, self.due) = (Some(points), false);
            return None;
        }
        self.due |= answers || self.remote != Some(points);
        // The scale is the user's once they have resized the window, but a
        // window that changes by itself is shown as large as it is.
        if !answers && self.remote != Some(points) {
            self.scale = 1.0;
        }
        self.remote = Some(points);
        self.take_on(room)
    }

    pub fn hold(&mut self) {
        self.held = true;
    }

    /// The content has got this size, and the user has let go of it if they held
    /// it. With `may_ask` the host's window can be resized.
    pub fn resized(&mut self, content: Extent, may_ask: bool, room: Extent) -> Outcome {
        self.held = false;
        let Some(remote) = self.remote.filter(|_| !near(content, self.settled)) else {
            return self.take_on(room).map_or(Outcome::Nothing, Outcome::TakeOn);
        };
        let before = std::mem::replace(&mut self.settled, content);
        if !may_ask {
            self.scale = (content.0 / remote.0).min(content.1 / remote.1);
            return Outcome::Nothing;
        }
        // A side the user has left alone is not asked to change: what it has here
        // is rounded, or more than it has there.
        let there = self.asked.map_or(remote, |(_, wanted)| wanted);
        let side = |now: f64, before: f64, there: f64| {
            let wanted = if (now - before).abs() <= SAME { there } else { (now / self.scale).round() };
            wanted.clamp(1.0, Size::MAX_SIDE.into())
        };
        let wanted = (side(content.0, before.0, there.0), side(content.1, before.1, there.1));
        let Some(size) = Size::new(wanted.0 as u32, wanted.1 as u32) else { return Outcome::Nothing };
        self.requests += 1;
        self.asked = Some((self.requests, wanted));
        Outcome::Ask(self.requests, size)
    }

    /// Not while the user is at it, and not while an answer is to come: what the
    /// host says before that is of a size that is about to go.
    fn take_on(&mut self, room: Extent) -> Option<Extent> {
        let (width, height) = self.remote.filter(|_| self.due && !self.held && self.asked.is_none())?;
        self.due = false;
        self.scale = self.scale.min(room.0 / width).min(room.1 / height);
        let content = ((width * self.scale).round().max(SMALLEST.0), (height * self.scale).round().max(SMALLEST.1));
        (!near(content, self.settled)).then_some(content)
    }
}

/// Smaller on a side and larger on none.
fn fell_short(got: Extent, wanted: Extent) -> bool {
    let smaller = got.0 < wanted.0 - SAME || got.1 < wanted.1 - SAME;
    smaller && got.0 <= wanted.0 + SAME && got.1 <= wanted.1 + SAME
}

fn near(a: Extent, b: Extent) -> bool {
    (a.0 - b.0).abs() <= SAME && (a.1 - b.1).abs() <= SAME
}

/// Where a frame of `size` goes that had its top left corner at `left` and `top`
/// (upwards from the bottom, as AppKit has it): there, unless it would reach out
/// of the screen. The result is its bottom left corner.
pub(super) fn placed((left, top): Extent, size: Extent, screen: (Extent, Extent)) -> Extent {
    let ((x, y), (width, height)) = screen;
    let left = left.min(x + width - size.0).max(x);
    // The title bar has to stay within reach, so the top counts most.
    let bottom = (top - size.1).max(y).min(y + height - size.1);
    (left, bottom)
}

#[cfg(test)]
mod tests;
