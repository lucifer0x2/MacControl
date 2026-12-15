//! The viewer without a window of its own, for measurements over a real path:
//! it receives for a while and prints the status line every five seconds. It
//! can also open one of the host's windows, beside Desktop or instead of it,
//! and switch Desktop on and off meanwhile, see `window`.

mod counted;
mod heard;
mod window;

use crate::display::DecodeCheck;
use crate::net::{self, Link, Route};
use counted::Counted;
use macremote_proto::InputEvent;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Long enough for the path to be open.
const NUDGE_AFTER: Duration = Duration::from_secs(10);
const WIGGLE_EVERY: Duration = Duration::from_millis(16);

pub struct Plan {
    pub route: Route,
    /// How long to receive, from the start.
    pub duration: Duration,
    pub desktop: bool,
    /// Keep the host's pointer circling, so that a still screen gives frames.
    pub wiggle: bool,
    /// Open the first of the host's windows whose app or title has this in it.
    pub window: Option<String>,
    /// Switch Desktop on and off so many times while the window is open.
    pub toggles: u32,
    /// Click into the window and type so many keys, before the toggles.
    pub keys: u32,
    /// One gesture of scrolling in the window, before the keys.
    pub scroll: Option<Scroll>,
}

/// Where in the window, 0..1 from its top left, and how far: so many steps of
/// ten points, down the page if positive and up if negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroll {
    pub x: f32,
    pub y: f32,
    pub steps: i32,
}

impl Scroll {
    /// From `X,Y,STEPS`.
    pub fn parse(text: &str) -> Option<Scroll> {
        let mut parts = text.split(',');
        let (x, y, steps) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let inside = |at: f32| (0.0..=1.0).contains(&at);
        (parts.next().is_none() && inside(x) && inside(y) && steps != 0).then_some(Scroll { x, y, steps })
    }
}

/// Runs the plan and prints what came of it. `Err` says why it stopped early.
pub fn run(plan: Plan) -> Result<(), String> {
    let started = Instant::now();
    let link = Link::new();
    let desktop = Counted::new(DecodeCheck::default());
    link.start(Some(Box::new(desktop.clone())), Arc::new(Headless));
    link.set_desktop(plan.desktop);
    link.set_desktop_focused(plan.window.is_none());
    link.connect(plan.route.clone(), true);
    let outcome = match &plan.window {
        Some(wanted) => window::run(&link, wanted, &plan, &desktop),
        None => {
            desktop_only(&link, plan.duration, plan.wiggle);
            Ok(())
        }
    };
    std::thread::sleep(plan.duration.saturating_sub(started.elapsed()));
    eprintln!("summary: {}", link.summary());
    eprintln!("desktop: {} frames shown", desktop.frames());
    link.close();
    outcome
}

/// One harmless input event after a while, so that the host's log shows
/// whether input arrives: the pointer goes to the middle of its screen.
fn desktop_only(link: &Link, duration: Duration, wiggle: bool) {
    std::thread::sleep(NUDGE_AFTER.min(duration));
    let pointer = |x: f32, y: f32| InputEvent::Pointer { x, y, buttons: 0, clicks: 0 };
    link.desktop_input(pointer(0.5, 0.5));
    let rest = duration.saturating_sub(NUDGE_AFTER);
    let started = Instant::now();
    while wiggle && started.elapsed() < rest {
        let angle = started.elapsed().as_secs_f32() * 4.0;
        link.desktop_input(pointer(0.5 + 0.05 * angle.cos(), 0.5 + 0.08 * angle.sin()));
        std::thread::sleep(WIGGLE_EVERY);
    }
}

/// The status line already goes to standard error every five seconds.
struct Headless;

impl net::Ui for Headless {
    fn hello(&self, width: u32, height: u32) {
        eprintln!("host display {width}x{height}");
    }
    fn status(&self, _text: String) {}
    fn connected(&self, connected: bool) {
        eprintln!("{}", if connected { "connected" } else { "disconnected" });
    }
    fn failed(&self, error: String) {
        eprintln!("gave up: {error}");
    }
    /// ssh has already printed the address.
    fn sign_in(&self, _url: &str) {}
    fn views_missing(&self) {
        eprintln!("gave up: the host can only be used with its desktop");
    }
}
