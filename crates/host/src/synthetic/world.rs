//! How the made-up Mac stands right now. A test changes it while a session runs.

use super::encoder::HeldFrame;
use super::DISPLAY;
use crate::stage::{Points, Problem, Surface};
use macremote_proto::MenuItem;
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Window {
    pub points: Points,
    pub pixels_per_point: f64,
    /// What the window server says instead while the window is being minimised.
    pub animated: Option<Points>,
    /// Neither minimised nor hidden.
    pub on_screen: bool,
    pub full_screen: bool,
    /// It stays the size it is when asked for another.
    pub rigid: bool,
    pub icon: Option<Vec<u8>>,
    /// `None` for "Window" and its number.
    pub title: Option<String>,
}

impl Window {
    /// On screen, at two pixels per point and without an icon.
    pub fn new(width: f64, height: f64) -> Window {
        let points = Points { width, height };
        Window {
            points,
            pixels_per_point: 2.0,
            animated: None,
            on_screen: true,
            full_screen: false,
            rigid: false,
            icon: None,
            title: None,
        }
    }

    fn surface(&self) -> Surface {
        let pixels = |points: f64| (points * self.pixels_per_point).round() as u32;
        Surface { points: self.points, pixels: (pixels(self.points.width), pixels(self.points.height)) }
    }
}

/// What has happened to one source, over all its captures.
#[derive(Debug, Clone, Default)]
pub struct Source {
    /// Captures that were begun, and those that run.
    pub begun: u32,
    pub running: u32,
    /// Pictures that were drawn.
    pub pictures: u32,
    /// Why the next captures fail.
    pub problem: Option<Problem>,
    /// Draws one picture per capture and size, and then nothing.
    pub still: bool,
    /// So many more are drawn although it is still, as after a last change.
    pub changes: u32,
    /// Its pictures are said to show the window in another size than it has.
    pub misdescribed: bool,
    /// The system has ended the captures up to this one.
    pub ended: u32,
    /// So many pictures come after a capture was given up.
    pub late: u32,
}

pub struct World {
    pub display: (u32, u32),
    pub display_id: u32,
    pub display_awake: bool,
    pub locked: bool,
    /// Whether `lock_screen` works.
    pub can_lock: bool,
    /// How often somebody asked for the display to wake.
    pub woken: u32,
    /// How often the windows were listed.
    pub lists: u32,
    pub windows: BTreeMap<u32, Window>,
    /// How long the hands take to say that a window was resized, after it was.
    pub resizing_takes: Duration,
    /// Encoders made from now on take no picture.
    pub encoders_fail: bool,
    /// So many pictures the fake encoder drops, as the real one does to keep to
    /// its bitrate.
    pub drops: u32,
    /// How long looking a source up takes, how many look-ups are under way, and
    /// the most there were at once.
    pub finding_takes: Duration,
    pub finding: u32,
    pub most_finding: u32,
    /// How long a capture takes to say that it has begun, its first picture
    /// being on its way already.
    pub starting_takes: Duration,
    /// Frames of the fake encoder that wait to come out late; `None` while they
    /// come out at once.
    pub held_frames: Option<Vec<HeldFrame>>,
    /// Pictures a second, at most.
    pub rate: u32,
    /// The menus of every window's app, and the items chosen in them, by window.
    pub menus: Vec<MenuItem>,
    pub chosen: Vec<(u32, Vec<u16>)>,
    sources: BTreeMap<u32, Source>,
}

impl World {
    pub fn new(display: (u32, u32)) -> World {
        World {
            display,
            display_id: 1,
            display_awake: true,
            locked: false,
            can_lock: true,
            woken: 0,
            lists: 0,
            windows: BTreeMap::new(),
            resizing_takes: Duration::ZERO,
            encoders_fail: false,
            drops: 0,
            finding_takes: Duration::ZERO,
            starting_takes: Duration::ZERO,
            finding: 0,
            most_finding: 0,
            held_frames: None,
            rate: 60,
            menus: Vec::new(),
            chosen: Vec::new(),
            sources: BTreeMap::new(),
        }
    }

    /// The display, or the window with this number.
    pub fn source(&mut self, source: u32) -> &mut Source {
        self.sources.entry(source).or_default()
    }

    /// The system ends what captures this source now.
    pub fn end_captures(&mut self, source: u32) {
        let source = self.source(source);
        source.ended = source.begun;
    }

    /// Its full size now, or why it cannot be captured.
    pub fn surface(&mut self, source: u32) -> Result<Surface, Problem> {
        if let Some(problem) = self.source(source).problem.clone() {
            return Err(problem);
        }
        if source != DISPLAY {
            return self.windows.get(&source).map(Window::surface).ok_or(Problem::NoSource);
        }
        if !self.display_awake {
            return Err(Problem::Failed("the display sleeps".into()));
        }
        let points = Points { width: self.display.0.into(), height: self.display.1.into() };
        Ok(Surface { points, pixels: self.display })
    }
}
