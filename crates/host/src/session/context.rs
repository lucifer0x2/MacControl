//! What everything in a session shares.

use super::ask::Ask;
use super::monitor::Monitor;
use super::outgoing::{Outgoing, Queue, Ways};
use super::turns::Turns;
use super::Options;
use crate::log;
use crate::stage::Stage;
use macremote_proto::{Message, ViewKey};
use macremote_transport::FrameStreams;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIZE_WAIT: Duration = Duration::from_secs(5);
const SIZE_RETRY: Duration = Duration::from_millis(250);

pub struct Context {
    pub stage: Arc<dyn Stage>,
    pub options: Options,
    pub queue: Arc<Queue>,
    pub frames: FrameStreams,
    pub ways: Ways,
    pub monitor: Arc<Monitor>,
    pub epoch: Instant,
    /// For looking up sources and beginning captures, and for drawing icons.
    pub captures: Turns,
    pub icons: Turns,
}

impl Context {
    pub fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    pub fn now_us(&self) -> u64 {
        self.epoch.elapsed().as_micros() as u64
    }

    pub fn send(&self, message: Message) {
        self.queue.push(Outgoing::Message(message.encode()));
    }

    /// Brings `locked` up to date. Returns whether that changed it.
    pub fn lock_changed(&self, locked: &mut bool) -> bool {
        let now = self.stage.is_locked();
        if now != *locked {
            log::info(&format!("screen {}", if now { "locked" } else { "unlocked" }));
        }
        std::mem::replace(locked, now) != now
    }

    /// The main display's size, waiting a little for a display to be there:
    /// while one takes over from another there may be none for a moment.
    pub fn display_size(&self) -> Option<(u32, u32)> {
        let deadline = Instant::now() + SIZE_WAIT;
        loop {
            let size = self.stage.display_size();
            if size.is_some() || Instant::now() >= deadline {
                return size;
            }
            std::thread::sleep(SIZE_RETRY);
        }
    }

    /// For `Picture`: has the loop look at once, not only at its next tick.
    pub fn waker(asks: &Sender<Ask>) -> impl Fn() + Send + Sync + 'static {
        let asks = asks.clone();
        move || drop(asks.send(Ask::Look))
    }
}

/// How a picture is called in the log. Never by its title.
pub fn name_of(key: Option<ViewKey>) -> String {
    match key {
        None => String::new(),
        Some(key) if key.is_desktop() => format!("desktop {key}: "),
        Some(key) => format!("window {key}: "),
    }
}
