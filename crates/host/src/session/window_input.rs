//! The hands for a single window. Every event is checked against the window as
//! it is at that moment, directly before it is posted; what would go anywhere
//! else is dropped. Only releasing what was pressed here needs no check.

mod behind;
pub mod delivery;
mod keys;
mod menus;
mod pointer;
mod resizing;
mod tail;
mod tally;
mod watch;

use super::hands::{CurrentGeometry, Geometry, Report, Reports, Wanted, WindowHands, KEYS_WAIT};
use crate::input::fingers::Fingers;
pub use crate::input::fingers::{Act, Button, Post};
use crate::input::hid::Hid;
use crate::log;
use crate::window::{aim, Desktop, Identity, Limited, Mac, Refusal, Size};
use behind::{Closing, Rest};
use macremote_proto::{ScrollPhase, WindowEvent, WindowInput};
use pointer::Frame;
use resizing::Resizing;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tail::Tail;
use watch::Watch;

/// How long one event or look may take, whatever has to be asked for it: what a
/// raised window is waited for, and a little more.
const AT_MOST: Duration = Duration::from_millis(600);
/// The same for a look at a window that nobody uses now.
const AT_MOST_BEHIND: Duration = Duration::from_millis(250);
/// When an event happened and until when it may wait, on the desktop's clock.
#[derive(Clone, Copy)]
struct Moment {
    at: Duration,
    until: Duration,
}

/// To be made and used on one thread, see `WindowHands`.
pub struct OneWindow<D, P> {
    window: Identity,
    geometry: Arc<CurrentGeometry>,
    reports: Reports,
    desktop: Limited<D>,
    wanted: Wanted,
    fingers: Fingers<P>,
    /// Since the first of the buttons now held was pressed.
    frame: Frame,
    /// Buttons whose press was refused and that the user still holds: moving on
    /// with them must not become a press somewhere else.
    ignored: u8,
    /// Whether the view has the viewer's focus.
    focused: bool,
    /// Of the next event, if that was said.
    happened: Option<Moment>,
    tail: Tail,
    /// When the window was last clicked.
    clicked: Option<Duration>,
    watch: Watch,
    resizing: Resizing,
    /// Between two looks without the focus.
    rest: Rest,
    closing: Closing,
    logged: Option<Refusal>,
}

/// The real hands: they ask this Mac and post at the HID tap.
pub fn for_window(window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports) -> impl WindowHands {
    OneWindow::new(window, geometry, reports, Mac::new(), Hid::new())
}

impl<D: Desktop, P: Post> OneWindow<D, P> {
    pub fn new(window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports, desktop: D, post: P) -> Self {
        OneWindow {
            window,
            geometry,
            reports,
            desktop: Limited::new(desktop),
            wanted: Wanted::default(),
            fingers: Fingers::new(post),
            frame: Frame::none(),
            ignored: 0,
            focused: false,
            happened: None,
            tail: Tail::default(),
            clicked: None,
            watch: Watch::default(),
            resizing: Resizing::default(),
            rest: Rest::default(),
            closing: Closing::default(),
            logged: None,
        }
    }

    fn refused(&mut self, refusal: Refusal) {
        if refusal == Refusal::Unwanted {
            return; // and whoever wants something else waits already
        }
        if self.logged.replace(refusal) != Some(refusal) {
            log::info(&format!("input for a window refused: {refusal:?}"));
        }
        self.evaluate();
    }

    fn evaluate(&mut self) {
        let now = self.desktop.now();
        // What keys are given up for is said until that is over.
        if self.watch.may_look(now) && self.tail.why(now).is_none() {
            let seen = if self.focused {
                aim::has_keyboard(&self.window, &self.desktop)
            } else {
                aim::controllable(&self.window, &self.desktop).map(|_| ())
            };
            if let Some(control) = self.watch.saw(now, seen) {
                (self.reports)(Report::Control(control));
            }
            let still_has = if seen == Err(Refusal::Gone) { self.desktop.still_has(&self.window) } else { Some(true) };
            if self.closing.saw(now, still_has) {
                (self.reports)(Report::Closed);
            }
        }
    }

    fn answered(&self, request: Option<u32>) {
        if let Some(request) = request {
            (self.reports)(Report::Resized { request });
        }
    }
}

impl<D: Desktop, P: Post> WindowHands for OneWindow<D, P> {
    fn while_wanted(&mut self, wanted: Wanted) {
        self.wanted = wanted;
    }

    fn happened(&mut self, at: Instant, until: Instant) {
        let now = self.desktop.now();
        let until = now + until.saturating_duration_since(Instant::now());
        self.happened = Some(Moment { at: now.saturating_sub(at.elapsed()), until });
    }

    fn act(&mut self, WindowInput { geometry, event }: WindowInput) {
        let now = self.desktop.now();
        let moment = self.happened.take().unwrap_or(Moment { at: now, until: now + KEYS_WAIT });
        self.desktop.allow(&self.wanted, AT_MOST);
        self.focused = true; // or it would not be asked
        let done = match event {
            WindowEvent::Key { code, down, flags } => self.key(code, down, flags, moment),
            WindowEvent::Pointer { x, y, buttons, clicks } => self.pointer(geometry, (x, y), buttons, clicks, moment),
            WindowEvent::Scroll { x, y, dx, dy, precise, phase } => {
                self.scroll(geometry, (x, y), (dx, dy), precise, phase, moment)
            }
        };
        match done {
            Err(refusal) => self.refused(refusal),
            // It may just have been brought back, or answer again.
            Ok(()) if self.watch.keeps_keys_out() => self.evaluate(),
            Ok(()) => {}
        }
    }

    fn too_late(&mut self, input: WindowInput) {
        match input.event {
            WindowEvent::Key { .. } => self.act(input),
            WindowEvent::Pointer { x, y, buttons, clicks } => {
                self.late_pointer(input.geometry, (x, y), buttons, clicks);
            }
            // The end of a gesture is a release.
            WindowEvent::Scroll { phase, .. } if phase.ends() => self.act(input),
            WindowEvent::Scroll { .. } => {}
        }
    }

    fn let_go(&mut self) {
        self.focused = false;
        self.fingers.release_keys();
        self.fingers.end_scroll(ScrollPhase::Cancelled);
        if self.fingers.buttons() != 0 {
            self.fingers.pointer(self.fingers.at(), 0, 1);
        }
    }

    fn focus_gained(&mut self) {
        self.desktop.allow(&self.wanted, AT_MOST);
        self.ignored = 0;
        self.focused = true;
        self.tail.ends();
        if let Err(refusal) = aim::bring_forward(&self.window, &self.desktop) {
            log::info(&format!("the window did not come to the front: {refusal:?}"));
        }
        self.evaluate();
    }

    fn menus(&mut self, request: u32) {
        self.read_menus(request);
    }

    fn press_menu(&mut self, request: u32, path: &[u16], title: &str) {
        self.choose_menu(request, path, title);
    }

    fn resize(&mut self, request: u32, points: macremote_proto::Size) {
        self.desktop.allow(&self.wanted, AT_MOST);
        let answered = self.resizing.ask(request, in_points(points), &self.window, &self.desktop);
        self.answered(answered);
    }

    fn look(&mut self) {
        self.desktop.allow(&self.wanted, AT_MOST);
        let answered = self.resizing.look(&self.window, &self.desktop);
        self.answered(answered);
        self.evaluate();
    }

    fn look_behind(&mut self, quiet: bool) {
        self.desktop.allow(&self.wanted, AT_MOST_BEHIND);
        let answered = self.resizing.look(&self.window, &self.desktop);
        self.answered(answered);
        let began = self.desktop.now();
        if quiet && self.rest.is_over(began) {
            self.evaluate();
            self.rest.after(began, self.desktop.now());
        }
    }
}

fn in_points(size: macremote_proto::Size) -> Size {
    Size { width: size.width().into(), height: size.height().into() }
}

#[cfg(test)]
mod busy_tests;
#[cfg(test)]
mod late_tests;
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod paste_tests;
#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod rig;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod theft_tests;
