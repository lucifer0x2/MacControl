//! What becomes of the views that run: captures that begin, break and begin
//! again, windows that change or close, encoders that give up.

use super::super::outgoing::Outgoing;
use super::super::picture::Step;
use super::super::window_side::Look;
use super::{Running, Views};
use crate::log;
use crate::stage::{Problem, Surface};
use macremote_proto::{AppIcon, Message, Size, StopReason, DESKTOP};
use std::sync::atomic::Ordering::Relaxed;

/// So many captures of a window in a row may break without a single picture.
const MOST_ATTEMPTS: u32 = 3;
/// So many pictures in a row may fail to be encoded.
const MOST_FAILURES: u32 = 3;

/// What a look at a view leads to.
enum Outcome {
    GoesOn,
    Found(Surface),
    Opened,
    Over(StopReason),
}

pub fn size((width, height): (u32, u32)) -> Size {
    let side = |side: u32| side.clamp(1, Size::MAX_SIDE.into());
    Size::new(side(width), side(height)).expect("within its limits")
}

impl Views {
    /// Goes on with what was waited for.
    pub fn progress(&mut self) {
        self.for_each(Running::progress);
    }

    /// At every tick.
    pub fn look_after_views(&mut self, now: u64) {
        self.progress();
        for (view, running) in &mut self.running {
            running.pipeline.serve_requests();
            // Until its source is found the view has no share, and `found` takes it.
            if self.budget.target(*view).is_none() {
                continue;
            }
            if let Some((cap, view_height)) = running.pipeline.remote.max_resolution.lock().unwrap().take() {
                self.budget.set_ceiling(*view, cap, view_height);
            }
        }
        self.look_at_windows(now);
        self.for_each(|running| running.check(now));
    }

    fn for_each(&mut self, mut look: impl FnMut(&mut Running) -> Outcome) {
        let views: Vec<u16> = self.running.keys().copied().collect();
        for view in views {
            let Some(running) = self.running.get_mut(&view) else { continue };
            let key = running.key;
            match look(running) {
                Outcome::GoesOn => {}
                Outcome::Found(surface) => self.found(view, surface),
                Outcome::Opened => self.opened(view),
                Outcome::Over(reason) => self.stop(key, reason),
            }
        }
    }

    /// The source is there: the size the capture begins with follows from it.
    fn found(&mut self, view: u16, surface: Surface) {
        let Some(running) = self.running.get_mut(&view) else { return };
        let native = match &mut running.pipeline.window {
            Some(window) => window.found(surface),
            None => surface.pixels,
        };
        if self.budget.target(view).is_none() {
            self.budget.add(self.context.now_ms(), view, native);
            if let Some((cap, view_height)) = running.pipeline.remote.max_resolution.lock().unwrap().take() {
                self.budget.set_ceiling(view, cap, view_height);
            }
        } else {
            self.budget.set_native(view, native);
        }
        if view == DESKTOP && native != self.native {
            let (before, now) = (self.native, native);
            log::info(&format!("display {}x{} -> {}x{}", before.0, before.1, now.0, now.1));
            self.native = native;
            self.hello();
        }
        self.share_out();
        if let (Some(running), Some(target)) = (self.running.get_mut(&view), self.budget.target(view)) {
            running.pipeline.begin(target);
        }
    }

    fn look_at_windows(&mut self, now: u64) {
        let stage = self.context.stage.clone();
        let views: Vec<u16> = self.running.keys().copied().collect();
        for view in views {
            // One whose capture has not begun yet has not been told of either.
            let Some(running) = self.running.get_mut(&view).filter(|running| running.announced) else { continue };
            let Some(window) = &mut running.pipeline.window else { continue };
            let look = window.look(now, stage.look_at(&window.identity));
            if look != Look::Gone {
                let identity = window.identity;
                window.retitle(now, || stage.title(&identity));
            }
            match look {
                Look::Same => {}
                Look::Gone => {
                    let key = running.key;
                    self.stop(key, StopReason::SourceClosed);
                }
                Look::Resized => {
                    self.budget.set_native(view, window.pixels());
                    if let Some(target) = self.budget.target(view) {
                        running.pipeline.apply_size(target);
                    }
                }
            }
        }
    }
}

impl Running {
    fn progress(&mut self) -> Outcome {
        let context = &self.pipeline.context;
        if let Some(icon) = self.icon.as_mut().and_then(|icon| icon.look(context, self.key.view)) {
            self.icon = None;
            // Without one the viewer has a picture of its own for it.
            if let Some(icon) = icon.and_then(|png| AppIcon::new(png).ok()) {
                let bytes = Message::AppIcon(icon).in_view(self.key).encode();
                let of = self.pipeline.video.shipping.clone();
                // Behind the first pictures rather than before them.
                context.queue.push_for(self.key.view, Outgoing::VideoMessage { of, frame: false, bytes });
            }
        }
        match self.pipeline.picture.poll() {
            Step::Nothing => Outcome::GoesOn,
            Step::Found(surface) => Outcome::Found(surface),
            Step::Began => {
                if self.announced {
                    log::info(&format!("{}capture restarted", self.pipeline.name()));
                    Outcome::GoesOn
                } else {
                    Outcome::Opened
                }
            }
            Step::Failed(problem) => {
                log::warn(&format!("{}no capture: {problem}", self.pipeline.name()));
                self.failed(problem)
            }
        }
    }

    fn failed(&mut self, problem: Problem) -> Outcome {
        match problem {
            Problem::NoPermission => Outcome::Over(StopReason::NoPermission),
            Problem::NoSource => Outcome::Over(StopReason::SourceClosed),
            Problem::Failed(_) if !self.announced => Outcome::Over(StopReason::CaptureFailed),
            // The desktop is there again sooner or later, as after a display has
            // slept. A window may be what cannot be captured.
            Problem::Failed(_) if self.pipeline.window.is_none() || self.attempts < MOST_ATTEMPTS => Outcome::GoesOn,
            Problem::Failed(_) => Outcome::Over(StopReason::CaptureFailed),
        }
    }

    /// Whether capture and encoder still do what they should.
    fn check(&mut self, now: u64) -> Outcome {
        let failures = self.pipeline.encoder.counters().failures.load(Relaxed);
        if failures >= MOST_FAILURES {
            return Outcome::Over(StopReason::EncoderFailed);
        }
        if failures > 0 {
            // With a still picture there would be no second try.
            self.pipeline.encoder.request_keyframe();
        }
        // A window that is not on screen gives no pictures, and its capture may
        // end. That is no reason to begin it over and over.
        if self.pipeline.window.as_ref().is_some_and(|window| !window.on_screen()) {
            return Outcome::GoesOn;
        }
        let no_picture = self.pipeline.picture.runs() && self.pipeline.expected().is_some_and(|it| it.at_a_loss(now));
        if !no_picture && !self.pipeline.picture.broken(now) {
            return Outcome::GoesOn;
        }
        if self.pipeline.window.is_some() {
            let pictures = self.pipeline.video.shipping.counts.pictures();
            if std::mem::replace(&mut self.pictures_before, pictures) < pictures {
                self.attempts = 0;
            }
            self.attempts += 1;
            if self.attempts > MOST_ATTEMPTS {
                return Outcome::Over(StopReason::CaptureFailed);
            }
        }
        self.pipeline.picture.find(now);
        Outcome::GoesOn
    }
}
