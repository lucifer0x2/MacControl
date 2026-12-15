//! A pause of a session with views: all of them end, and the connection stays.

use super::super::standby::summary;
use super::Views;
use crate::log;
use crate::stage::StaysAwake;
use macremote_proto::{Message, StopReason};
use macremote_transport::PathReport;
use std::time::Instant;

/// Whether the display is there again after a pause is asked this often.
pub const WAKE_LOOK_MS: u64 = 250;

pub enum Standby {
    Off,
    /// Since when, and what the path had carried by then.
    On(Instant, PathReport),
    /// The display was asked to wake, and was last looked at then.
    Waking(Option<u64>),
}

impl Views {
    pub fn pause(&mut self, lock_screen: bool, clipboard_sent: u32) {
        self.stop_all(StopReason::Asked);
        let stage = self.context.stage.clone();
        // The display may go to sleep now, the Mac may not.
        self.awake = stage.keep_awake(StaysAwake::System);
        let lock_failed = lock_screen && !stage.lock_screen();
        self.locked = stage.is_locked();
        self.suspend_clipboard();
        self.standby = Standby::On(Instant::now(), self.threads.handle().report());
        // No view goes on counting its frames after this, so there is no first one.
        self.context.send(Message::Paused { first_frame: 0, clipboard_sent, locked: self.locked, lock_failed });
        log::info(&format!("paused, locked={}, lock_failed={lock_failed}", self.locked));
    }

    /// The viewer is told once the display is awake, and starts the views again
    /// that it wants.
    pub fn resume(&mut self) {
        let Standby::On(since, before) = self.standby else { return };
        log::info(&summary(true, since.elapsed(), before, self.threads.handle().report()));
        let stage = &self.context.stage;
        stage.declare_activity();
        self.awake = stage.keep_awake(StaysAwake::Display);
        let now = self.context.now_ms();
        self.budget.resume(now);
        (self.last_adapt, self.last_log) = (now, now);
        self.standby = Standby::Waking(None);
    }
}
