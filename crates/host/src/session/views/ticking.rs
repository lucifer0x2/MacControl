//! What is done for all views together, several times a second.

use super::super::{ADAPT_EVERY_MS, LOG_EVERY_MS, STATE_EVERY_MS};
use super::standby::{Standby, WAKE_LOOK_MS};
use super::Views;
use crate::adapt::Signals;
use crate::log;
use macremote_proto::{Message, StopReason, VIEWS_SINCE};

impl Views {
    pub fn tick(&mut self) {
        let now = self.context.now_ms();
        if self.context.lock_changed(&mut self.locked) {
            if self.locked {
                self.stop_windows(StopReason::Locked);
                self.withdraw_list();
            }
            self.suspend_clipboard();
            self.say_state(now);
        }
        self.answer_list();
        match self.standby {
            Standby::On(..) => return,
            Standby::Waking(looked) if looked.is_none_or(|looked| now - looked >= WAKE_LOOK_MS) => {
                self.standby = Standby::Waking(Some(now));
                if self.context.stage.display_awake() {
                    self.standby = Standby::Off;
                    self.context.send(Message::Resumed { locked: self.locked });
                }
            }
            _ => {}
        }
        self.look_after_views(now);
        if now - self.last_adapt >= ADAPT_EVERY_MS {
            self.last_adapt = now;
            self.adapt(now);
        }
        self.share_out();
        if now - self.last_state >= STATE_EVERY_MS {
            self.say_state(now);
        }
        if now - self.last_log >= LOG_EVERY_MS {
            self.last_log = now;
            for line in self.running.values_mut().filter_map(|running| running.pipeline.report(now)) {
                log::info(&line);
            }
            log::info(&self.path.line(self.threads.handle().report()));
        }
    }

    /// There is one path, so the worst view speaks for all of them.
    fn adapt(&mut self, now: u64) {
        let mut signals = Signals { backlog_ms: self.context.queue.backlog_ms(), ..Signals::default() };
        let mut used = Vec::with_capacity(self.running.len());
        for (view, running) in &mut self.running {
            let seen = running.pipeline.look_back(now);
            signals.delay_p50_ms = signals.delay_p50_ms.max(seen.delay_p50_ms);
            signals.backlog_ms = signals.backlog_ms.max(seen.backlog_ms);
            used.push((*view, seen.used_bps));
        }
        signals.used_bps = self.budget.proof(&used);
        self.budget.update(now, signals);
    }

    pub fn hello(&self) {
        let (width, height) = self.native;
        self.context.send(Message::Hello { version: VIEWS_SINCE, width, height, locked: self.locked });
    }

    fn say_state(&mut self, now: u64) {
        self.last_state = now;
        let on = matches!(self.standby, Standby::Off | Standby::Waking(_));
        let bitrate_bps = if on { self.budget.bitrate_bps() } else { 0 };
        self.context.send(Message::State { locked: self.locked, bitrate_bps });
    }
}
