//! The window's size here and that of the host's window, see `fit`.

use super::super::blank::FIRST_SIZE;
use super::super::fit::{placed, Extent, Outcome};
use super::Ui;
use crate::helper::FromWindow;
use objc2_foundation::{NSPoint, NSRect, NSSize};

impl Ui {
    pub fn hold_edge(&self) {
        self.fit.borrow_mut().hold();
    }

    /// The window has another size, and whoever gave it that is done.
    pub fn resized(&self) {
        self.overlay.fit_label();
        if self.adjusting.get() {
            return;
        }
        let situation = self.situation.get();
        let outcome = self.fit.borrow_mut().resized(self.content(), situation.can_be_resized(), self.room());
        match (outcome, situation.state) {
            (Outcome::Ask(request, points), Some((key, _))) => {
                self.voice.say(FromWindow::Resize { key, request, points });
            }
            (Outcome::TakeOn(content), _) => self.take_on(content, false),
            _ => {}
        }
        self.report_covers();
    }

    pub fn report_covers(&self) {
        let ((width, height), scale) = (self.content(), self.window.backingScaleFactor());
        let pixels = |points: f64| (points * scale).round().clamp(0.0, u16::MAX.into()) as u16;
        let covers = (pixels(width), pixels(height));
        if self.opened.get() && self.covers.replace(covers) != covers {
            self.voice.say(FromWindow::Covers { width: covers.0, height: covers.1 });
        }
    }

    /// Gives the content this size, in the middle of the screen if it is new.
    pub(super) fn take_on(&self, (width, height): Extent, new: bool) {
        self.adjusting.set(true);
        let now = self.window.frame();
        let content = NSRect::new(NSPoint::ZERO, NSSize::new(width, height));
        let size = self.window.frameRectForContentRect(content).size;
        let origin = self.window.screen().map_or(now.origin, |screen| {
            let visible = screen.visibleFrame();
            let screen = ((visible.origin.x, visible.origin.y), (visible.size.width, visible.size.height));
            let top_left = (now.origin.x, now.origin.y + now.size.height);
            let (x, y) = placed(top_left, (size.width, size.height), screen);
            NSPoint::new(x, y)
        });
        self.window.setFrame_display(NSRect::new(origin, size), true);
        if new {
            self.window.center();
        }
        self.adjusting.set(false);
        self.fit.borrow_mut().settled(self.content());
        self.report_covers();
    }

    pub(super) fn content(&self) -> Extent {
        let size = self.window.contentRectForFrameRect(self.window.frame()).size;
        (size.width, size.height)
    }

    /// The largest content the screen has place for.
    pub(super) fn room(&self) -> Extent {
        let Some(screen) = self.window.screen() else { return (FIRST_SIZE.width, FIRST_SIZE.height) };
        let size = self.window.contentRectForFrameRect(screen.visibleFrame()).size;
        (size.width.max(1.0), size.height.max(1.0))
    }
}
