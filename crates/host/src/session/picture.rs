//! Keeps the capture of one session going: the system may stop it, and the
//! display it shows may stop being the main one, as when a sleeping display
//! wakes and the virtual one that stood in for it goes away.

use crate::capture::{Capture, CaptureConfig};
use crate::{display, log};

const RETRY_MS: u64 = 2_000;

/// What is kept going: a `Capture`, except in tests.
pub trait Source {
    fn reconfigure(&self, config: CaptureConfig);
    /// The system has stopped it.
    fn stopped(&self) -> bool;
}

impl Source for Capture {
    fn reconfigure(&self, config: CaptureConfig) {
        Capture::reconfigure(self, config);
    }
    fn stopped(&self) -> bool {
        Capture::stopped(self)
    }
}

pub struct Picture<C, S> {
    /// Starts a capture of what is the main display by then.
    begin: S,
    capture: Option<C>,
    /// The main display when the capture was started.
    display: u32,
    last_try_ms: Option<u64>,
    /// `stop` was called, and the capture has not come back since.
    away: bool,
}

impl<C: Source, S: Fn(CaptureConfig) -> Result<C, String>> Picture<C, S> {
    pub fn start(config: CaptureConfig, begin: S) -> Result<Picture<C, S>, String> {
        let display = display::main_id();
        let capture = Some(begin(config)?);
        Ok(Picture { begin, capture, display, last_try_ms: None, away: false })
    }

    pub fn reconfigure(&self, config: CaptureConfig) {
        if let Some(capture) = &self.capture {
            capture.reconfigure(config);
        }
    }

    /// Captures nothing until `restart`, which is due at once.
    pub fn stop(&mut self) {
        self.capture = None;
        self.last_try_ms = None;
        self.away = true;
    }

    /// Nothing is captured, or the wrong display.
    fn lost(&self) -> bool {
        self.capture.as_ref().is_none_or(C::stopped) || self.display != display::main_id()
    }

    /// Whether `restart` is due.
    pub fn broken(&self, now_ms: u64) -> bool {
        self.lost() && self.last_try_ms.is_none_or(|last| now_ms - last >= RETRY_MS)
    }

    /// Whether the capture runs again after `stop`, however many tries that
    /// took. Says so once.
    pub fn came_back(&mut self) -> bool {
        let back = self.away && !self.lost();
        self.away &= !back;
        back
    }

    /// Captures what is the main display now.
    pub fn restart(&mut self, now_ms: u64, config: CaptureConfig) {
        self.last_try_ms = Some(now_ms);
        self.capture = None;
        let before = std::mem::replace(&mut self.display, display::main_id());
        match (self.begin)(config) {
            Ok(capture) => {
                log::info(&format!("capture restarted, display {before} -> {}", self.display));
                self.capture = Some(capture);
            }
            Err(error) => log::warn(&format!("capture restart failed: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    const CONFIG: CaptureConfig = CaptureConfig { width: 2, height: 2, fps: 60, bgra: false };

    /// Stopped by the system when told to.
    struct Fake(Rc<Cell<bool>>);

    impl Source for Fake {
        fn reconfigure(&self, _config: CaptureConfig) {}
        fn stopped(&self) -> bool {
            self.0.get()
        }
    }

    #[test]
    fn it_is_back_after_a_stop_only_once_a_capture_runs() {
        let (asleep, stopped) = (Cell::new(false), Rc::new(Cell::new(false)));
        let begin = |_| if asleep.get() { Err("no display".to_string()) } else { Ok(Fake(stopped.clone())) };
        let mut picture = Picture::start(CONFIG, begin).unwrap();
        assert!(!picture.broken(0) && !picture.came_back(), "it was never away");

        picture.stop();
        asleep.set(true);
        for now in [10, 10 + RETRY_MS] {
            assert!(picture.broken(now) && !picture.came_back());
            picture.restart(now, CONFIG);
            assert!(!picture.came_back(), "the display still sleeps");
            assert!(!picture.broken(now + RETRY_MS - 1), "not tried all the time");
        }
        asleep.set(false);
        picture.restart(10 + 2 * RETRY_MS, CONFIG);
        assert!(picture.came_back());
        assert!(!picture.came_back(), "said once");
    }

    #[test]
    fn one_that_the_system_stops_at_once_does_not_count() {
        let stopped = Rc::new(Cell::new(false));
        let mut picture = Picture::start(CONFIG, |_| Ok(Fake(stopped.clone()))).unwrap();
        picture.stop();
        stopped.set(true);
        picture.restart(0, CONFIG);
        assert!(!picture.came_back());
        stopped.set(false);
        picture.restart(RETRY_MS, CONFIG);
        assert!(picture.came_back());
        // Lost without a pause: there is nobody to tell.
        stopped.set(true);
        assert!(picture.broken(2 * RETRY_MS));
        stopped.set(false);
        picture.restart(2 * RETRY_MS, CONFIG);
        assert!(!picture.came_back());
    }
}
