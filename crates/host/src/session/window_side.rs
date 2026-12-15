//! What a view of a window has that the one of the desktop has not: a size
//! that can change at any time, a place on the screen that it can lose, and
//! hands that may be turned away.

use super::expected::{Expected, Wanted};
use super::hands::{CurrentGeometry, Geometry, Report};
use super::outgoing::Queue;
use super::owed::Owed;
use super::settling::{Settled, Settling};
use super::teller::Teller;
use super::video::Video;
use crate::stage::{Encode, Identity, Points, Seen, Surface};
use macremote_proto::{Control, Message, Name, Size, ViewKey, ViewOnly, WindowState};
use std::sync::Arc;
use std::time::Instant;

/// How often the title of an open window is read again.
const TITLE_EVERY_MS: u64 = 1000;

/// What a look at the window has shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Same,
    /// Its full size in pixels is another one: `WindowSide::take_size` is next.
    Resized,
    Gone,
}

pub struct WindowSide {
    pub identity: Identity,
    pub geometry: Arc<CurrentGeometry>,
    pub expected: Arc<Expected>,
    teller: Arc<Teller>,
    /// `None` until the window has been looked up.
    settling: Option<Settling>,
    size: Points,
    pixels_per_point: f64,
    /// Counts the sizes.
    number: u32,
    on_screen: bool,
    /// What the hands say.
    control: Control,
    /// The title the viewer was told last, and when to read it again.
    title: Option<String>,
    title_due_ms: u64,
}

impl WindowSide {
    pub fn new(key: ViewKey, identity: Identity, queue: Arc<Queue>) -> WindowSide {
        WindowSide {
            identity,
            geometry: Arc::default(),
            expected: Arc::default(),
            teller: Arc::new(Teller::new(key, queue)),
            settling: None,
            size: Points { width: 1.0, height: 1.0 },
            pixels_per_point: 1.0,
            number: 0,
            on_screen: true,
            control: Control::ViewOnly(ViewOnly::NotIdentified),
            title: None,
            title_due_ms: 0,
        }
    }

    /// The window has been looked up, for the first time or for another capture.
    /// Returns its full size in pixels.
    pub fn found(&mut self, surface: Surface) -> (u32, u32) {
        self.expected.start_over();
        self.pixels_per_point = f64::from(surface.pixels.0) / surface.points.width.max(1.0);
        if self.settling.is_none() {
            self.size = surface.points;
            self.settling = Some(Settling::new(surface.points));
            self.geometry.set(Geometry { number: 0, points: rounded(surface.points) });
        }
        self.pixels()
    }

    /// The window's full size in pixels.
    pub fn pixels(&self) -> (u32, u32) {
        let pixels = |points: f64| (points * self.pixels_per_point).round().max(1.0) as u32;
        (pixels(self.size.width), pixels(self.size.height))
    }

    /// The capture runs: tells the viewer about the window.
    pub fn open(&self) {
        self.teller.open(WindowState {
            geometry: self.number,
            points: rounded(self.size),
            pixels: size_of(self.pixels()),
            first_frame: 0,
            control: self.effective(),
            resize: None,
        });
    }

    pub fn on_screen(&self) -> bool {
        self.on_screen
    }

    pub fn report(&mut self, now_ms: u64, report: Report) {
        match report {
            Report::Control(control) => {
                self.control = control;
                self.tell_control();
            }
            Report::Resized { request } => {
                if let Some(settling) = &mut self.settling {
                    settling.asked(now_ms, request);
                }
            }
            // Ends the view, see `Views::take`.
            Report::Closed => {}
            Report::Menus { request, menus } => self.teller.say(Message::Menus { request, menus }),
            Report::MenuPressed { request, outcome } => self.teller.say(Message::MenuPressed { request, outcome }),
        }
    }

    pub fn look(&mut self, now_ms: u64, seen: Seen) -> Look {
        let points = match seen {
            Seen::Gone => return Look::Gone,
            Seen::OffScreen => {
                self.settling.iter_mut().for_each(Settling::out_of_sight);
                None
            }
            Seen::OnScreen(points) => Some(points),
        };
        if std::mem::replace(&mut self.on_screen, points.is_some()) != points.is_some() {
            self.tell_control();
        }
        let settled = points.zip(self.settling.as_mut()).and_then(|(points, settling)| {
            let pictured = self.expected.has_shown(points);
            settling.look(now_ms, points, pictured)
        });
        if self.settling.as_ref().is_some_and(Settling::is_changing) {
            // Nor can a picture have the expected size. That is not the
            // capture's fault, however long it takes.
            self.expected.begun(now_ms);
        }
        let (look, answers) = match settled {
            Some(Settled::Size(size, answers)) => {
                self.size = size;
                (Look::Resized, answers)
            }
            Some(Settled::Answer(request)) => (Look::Same, Some(request)),
            None => match self.expected.density_change() {
                Some(change) => {
                    self.pixels_per_point *= change;
                    (Look::Resized, None)
                }
                None => (Look::Same, None),
            },
        };
        if look == Look::Resized {
            self.number += 1;
            self.teller.size_is_coming(self.number);
        }
        // Often later than the size has settled, and earlier than it is shown.
        if let Some(request) = answers {
            self.teller.answer(request);
        }
        look
    }

    /// Reads the title once a second with `read`, and tells the viewer when it is
    /// another than told. The first time it is told anyway: the list it was
    /// opened from may be older. A title that cannot be read changes nothing.
    pub fn retitle(&mut self, now_ms: u64, read: impl FnOnce() -> Option<String>) {
        if now_ms < self.title_due_ms {
            return;
        }
        self.title_due_ms = now_ms + TITLE_EVERY_MS;
        let Some(title) = read().filter(|title| self.title.as_ref() != Some(title)) else { return };
        self.teller.title(Name::new(&title));
        self.title = Some(title);
    }

    /// Nothing is shown any more but the window's new size, in pictures of
    /// `pixels`. The viewer is told with the first of them.
    pub fn take_size(&mut self, pixels: (u32, u32), video: &Video, encoder: &dyn Encode, owed: &Owed, epoch: Instant) {
        let (number, points, full) = (self.number, rounded(self.size), size_of(self.pixels()));
        let now = epoch.elapsed();
        self.expected.set(now.as_millis() as u64, Wanted { points: self.size, pixels }, || {
            // Pictures from before are either in the encoder by now, with an
            // earlier time, or will not get there.
            encoder.forget_picture();
            owed.forget();
            let teller = self.teller.clone();
            video.announce(epoch.elapsed().as_micros() as u64, move |first| teller.size(number, points, full, first));
        });
        self.geometry.set(Geometry { number, points });
    }

    /// The same size in pictures of `pixels`.
    pub fn take_pixels(&self, now_ms: u64, pixels: (u32, u32), owed: &Owed) {
        self.expected.set(now_ms, Wanted { points: self.size, pixels }, || owed.forget());
    }

    fn effective(&self) -> Control {
        if self.on_screen {
            self.control
        } else {
            Control::ViewOnly(ViewOnly::NotOnScreen)
        }
    }

    fn tell_control(&self) {
        let control = self.effective();
        self.teller.change(|state| state.control = control);
    }
}

/// As the viewer is told. A window is never empty, nor larger than `Size` can say.
fn rounded(points: Points) -> Size {
    let side = |side: f64| if side.is_finite() { side.round().max(1.0) as u32 } else { 1 };
    size_of((side(points.width), side(points.height)))
}

fn size_of((width, height): (u32, u32)) -> Size {
    let side = |side: u32| side.clamp(1, Size::MAX_SIDE.into());
    Size::new(side(width), side(height)).expect("within its limits")
}
