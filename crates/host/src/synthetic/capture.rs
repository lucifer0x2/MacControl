//! Captures of the made-up Mac: a thread each that draws pictures and hands
//! them on, as ScreenCaptureKit does from a queue of its own.

use super::pictures::{self, Mark};
use super::world::World;
use super::DISPLAY;
use crate::stage::{CaptureConfig, Captured, Content, Found, PictureSink, Points, Problem, Shot, Surface};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A source that was found.
pub struct Capturing {
    pub world: Arc<Mutex<World>>,
    pub source: u32,
    pub surface: Surface,
}

struct Running {
    world: Arc<Mutex<World>>,
    source: u32,
    /// Counts the captures of the source, from 1.
    run: u32,
    config: Mutex<CaptureConfig>,
    given_up: AtomicBool,
}

impl Found for Capturing {
    fn surface(&self) -> Surface {
        self.surface
    }

    fn start(self: Box<Self>, config: CaptureConfig, sink: PictureSink) -> Result<Box<dyn Captured>, Problem> {
        let (run, takes) = {
            let mut world = self.world.lock().unwrap();
            world.surface(self.source)?;
            let takes = world.starting_takes;
            let source = world.source(self.source);
            source.begun += 1;
            source.running += 1;
            (source.begun, takes)
        };
        let Capturing { world, source, .. } = *self;
        let (config, given_up) = (Mutex::new(config), AtomicBool::new(false));
        let running = Arc::new(Running { world, source, run, config, given_up });
        let drawing = running.clone();
        std::thread::Builder::new()
            .name("synthetic".into())
            .spawn(move || drawing.draw(&sink))
            .map_err(|error| Problem::Failed(error.to_string()))?;
        std::thread::sleep(takes);
        Ok(Box::new(Handle(running)))
    }
}

struct Handle(Arc<Running>);

impl Captured for Handle {
    fn reconfigure(&self, config: CaptureConfig) {
        *self.0.config.lock().unwrap() = config;
    }
    fn stopped(&self) -> bool {
        self.0.ended()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.0.given_up.store(true, SeqCst);
        self.0.world.lock().unwrap().source(self.0.source).running -= 1;
    }
}

impl Running {
    fn ended(&self) -> bool {
        self.world.lock().unwrap().source(self.source).ended >= self.run
    }

    fn draw(&self, sink: &PictureSink) {
        let mut next = Instant::now();
        let mut drawn = None;
        while !self.given_up.load(SeqCst) && !self.ended() {
            let config = *self.config.lock().unwrap();
            if let Some((mark, points, pixels_per_point)) = self.next(config, &mut drawn) {
                self.hand_on(sink, config, mark, points, pixels_per_point);
            }
            let rate = self.world.lock().unwrap().rate.min(config.fps).max(1);
            next = (next + Duration::from_secs(1) / rate).max(Instant::now());
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        // What was on its way when the capture ended.
        let late = self.world.lock().unwrap().source(self.source).late;
        for _ in 0..late {
            let config = *self.config.lock().unwrap();
            if let Some((mark, points, pixels_per_point)) = self.next(config, &mut None) {
                self.hand_on(sink, config, mark, points, pixels_per_point);
            }
        }
    }

    /// The mark of the next picture and the size of what it shows, if there is
    /// to be one. `drawn` is what the last one was drawn for.
    fn next(&self, config: CaptureConfig, drawn: &mut Option<(CaptureConfig, Points)>) -> Option<(Mark, Points, f64)> {
        let mut world = self.world.lock().unwrap();
        let (points, pixels_per_point) = if self.source == DISPLAY {
            let (width, height) = world.display;
            (Points { width: width.into(), height: height.into() }, 1.0)
        } else {
            let window = world.windows.get(&self.source).filter(|window| window.on_screen)?;
            (window.points, window.pixels_per_point)
        };
        let source = world.source(self.source);
        if source.still && drawn.is_some_and(|drawn| drawn == (config, points)) {
            source.changes = source.changes.checked_sub(1)?;
        }
        *drawn = Some((config, points));
        source.pictures += 1;
        Some((
            Mark { source: self.source as u16, run: self.run as u8, count: source.pictures },
            points,
            pixels_per_point,
        ))
    }

    fn hand_on(&self, sink: &PictureSink, config: CaptureConfig, mark: Mark, points: Points, pixels_per_point: f64) {
        let image = pictures::draw((config.width, config.height), config.bgra, mark);
        // As large as fits, without another shape.
        let full = (points.width * pixels_per_point, points.height * pixels_per_point);
        let scale = (f64::from(config.width) / full.0).min(f64::from(config.height) / full.1).min(1.0);
        let size = Points { width: points.width * scale, height: points.height * scale };
        let misdescribed = self.world.lock().unwrap().source(self.source).misdescribed;
        let scale = if misdescribed { scale * 1.3 } else { scale };
        let content = (self.source != DISPLAY).then_some(Content { size, scale, pixels_per_point });
        sink(&Shot { image: &image, content });
    }
}
