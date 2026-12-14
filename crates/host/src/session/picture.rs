//! Keeps the capture of one session going: the system may stop it, and the
//! display it shows may stop being the main one, as when a sleeping display
//! wakes and the virtual one that stood in for it goes away.

use crate::capture::{Capture, CaptureConfig, FrameSink};
use crate::{display, log};

const RETRY_MS: u64 = 2_000;

pub struct Picture<S: Fn() -> FrameSink> {
    sink: S,
    capture: Option<Capture>,
    /// The main display when the capture was started.
    display: u32,
    last_try_ms: Option<u64>,
}

impl<S: Fn() -> FrameSink> Picture<S> {
    /// Every capture gets a sink of its own from `sink`.
    pub fn start(config: CaptureConfig, sink: S) -> Result<Picture<S>, String> {
        let display = display::main_id();
        let capture = Some(Capture::start(config, sink())?);
        Ok(Picture { sink, capture, display, last_try_ms: None })
    }

    pub fn reconfigure(&self, config: CaptureConfig) {
        if let Some(capture) = &self.capture {
            capture.reconfigure(config);
        }
    }

    /// Whether `restart` is due: nothing is captured, or the wrong display.
    pub fn broken(&self, now_ms: u64) -> bool {
        let lost = self.capture.as_ref().is_none_or(Capture::stopped) || self.display != display::main_id();
        lost && self.last_try_ms.is_none_or(|last| now_ms - last >= RETRY_MS)
    }

    /// Captures what is the main display now.
    pub fn restart(&mut self, now_ms: u64, config: CaptureConfig) {
        self.last_try_ms = Some(now_ms);
        self.capture = None;
        let before = std::mem::replace(&mut self.display, display::main_id());
        match Capture::start(config, (self.sink)()) {
            Ok(capture) => {
                log::info(&format!("capture restarted, display {before} -> {}", self.display));
                self.capture = Some(capture);
            }
            Err(error) => log::warn(&format!("capture restart failed: {error}")),
        }
    }
}
