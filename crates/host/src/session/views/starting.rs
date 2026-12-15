//! Beginning and ending a view.

use super::super::ask::Ask;
use super::super::context::Context;
use super::super::monitor::{Counts, ViewState};
use super::super::outgoing::Outgoing;
use super::super::pipeline::Pipeline;
use super::super::remote::Remote;
use super::super::typing::ViewHands;
use super::icon::Icon;
use super::{Running, Standby, Views};
use crate::log;
use crate::stage::{Identity, Seen};
use macremote_proto::{Message, Source, StartView, StopReason, ViewKey};
use std::sync::Arc;

/// More than anybody looks at. Each has an encoder session and a capture.
const MOST_VIEWS: usize = 16;

impl Views {
    pub fn start(&mut self, start: StartView, remote: Arc<Remote>) {
        let key = start.key;
        // Reads in the same order as the reader thread, which has sorted out
        // what is out of date. An older generation that still runs ends here.
        if let Some(before) = self.generations.current(key.view) {
            self.stop(before, StopReason::Asked);
        }
        if !self.generations.start(key) {
            return;
        }
        let window = match self.source(&start) {
            Ok(window) => window,
            Err(reason) => return self.refuse(key, reason),
        };
        log::info(&format!("view {key} starts"));
        let pipeline = Pipeline::new(&self.context, Some(key), window, remote, Context::waker(&self.asks));
        pipeline.video.shipping.lane.set_focused(self.focused == Some(key));
        let mut running = Running { key, pipeline, announced: false, attempts: 0, pictures_before: 0, icon: None };
        running.pipeline.picture.find(self.context.now_ms());
        self.running.insert(key.view, running);
        self.suspend_clipboard();
    }

    /// What is to be shown: a window, or the desktop for `None`.
    fn source(&self, start: &StartView) -> Result<Option<Identity>, StopReason> {
        if matches!(self.standby, Standby::On(..)) {
            return Err(StopReason::Asked);
        }
        if self.running.len() >= MOST_VIEWS {
            return Err(StopReason::NotAvailable);
        }
        let handle = match (start.source, start.key.is_desktop()) {
            (Source::Desktop, true) => return Ok(None),
            (Source::Window(handle), false) => handle,
            _ => return Err(StopReason::NotAvailable),
        };
        // Not only what the last tick saw.
        if self.locked || self.context.stage.is_locked() {
            return Err(StopReason::Locked);
        }
        let window = self.handles.window(handle.0).ok_or(StopReason::NotAvailable)?;
        match self.context.stage.look_at(&window) {
            // It may have gone there since it was listed.
            Seen::OnScreen(_) if self.context.stage.is_full_screen(&window) => Err(StopReason::NotAvailable),
            Seen::OnScreen(_) => Ok(Some(window)),
            Seen::OffScreen => Err(StopReason::NotAvailable),
            Seen::Gone => Err(StopReason::SourceClosed),
        }
    }

    fn refuse(&mut self, key: ViewKey, reason: StopReason) {
        log::info(&format!("view {key} is refused: {reason:?}"));
        self.generations.stop(key);
        self.context.send(Message::ViewStopped { key, reason });
    }

    /// The viewer wants this generation and every older one to end, and an
    /// answer also when there is nothing to do.
    pub fn stop_asked(&mut self, key: ViewKey) {
        match self.generations.current(key.view).filter(|current| current.generation <= key.generation) {
            Some(current) => {
                let counts = self.finish(current);
                self.generations.stop(key);
                self.ended(key, counts, StopReason::Asked);
            }
            None => {
                self.generations.stop(key);
                self.context.send(Message::ViewStopped { key, reason: StopReason::Asked });
            }
        }
    }

    pub fn stop(&mut self, key: ViewKey, reason: StopReason) {
        let counts = self.finish(key);
        self.ended(key, counts, reason);
    }

    fn ended(&mut self, key: ViewKey, counts: Option<Arc<Counts>>, reason: StopReason) {
        log::info(&format!("view {key} has stopped: {reason:?}"));
        match counts {
            Some(of) => self.context.queue.push(Outgoing::Last { of, key, reason }),
            None => self.context.send(Message::ViewStopped { key, reason }),
        }
        self.share_out();
        self.suspend_clipboard();
    }

    pub fn stop_windows(&mut self, reason: StopReason) {
        self.stop_those(|key| !key.is_desktop(), reason);
    }

    pub fn stop_all(&mut self, reason: StopReason) {
        self.stop_those(|_| true, reason);
    }

    fn stop_those(&mut self, which: impl Fn(ViewKey) -> bool, reason: StopReason) {
        let keys: Vec<ViewKey> = self.running.values().map(|running| running.key).filter(|key| which(*key)).collect();
        for key in keys {
            self.stop(key, reason);
        }
    }

    /// Ends a view: first its input, then its picture. Once this returns
    /// nothing of it follows, and no other view has noticed anything. Returns
    /// what was counted of it.
    pub fn finish(&mut self, key: ViewKey) -> Option<Arc<Counts>> {
        let running = self.running.remove(&key.view)?;
        let counts = running.pipeline.video.shipping.counts.clone();
        let now = self.context.now_ms();
        self.generations.stop(key);
        self.threads.typing.close(key);
        running.pipeline.close();
        if self.focused == Some(key) {
            self.focused = None;
            self.context.queue.focus(None);
        }
        self.budget.remove(now, key.view);
        Some(counts)
    }

    /// The capture of a view runs for the first time.
    pub fn opened(&mut self, view: u16) {
        let Some(running) = self.running.get_mut(&view) else { return };
        let (key, stage) = (running.key, self.context.stage.clone());
        running.announced = true;
        running.pipeline.video.shipping.counts.set_state(ViewState::Running);
        let pixels = match &running.pipeline.window {
            Some(window) => window.pixels(),
            None => self.native,
        };
        self.context.send(Message::ViewStarted { key, pixels: super::progress::size(pixels) });
        let Some(window) = &running.pipeline.window else {
            running.pipeline.video.open();
            return self.threads.typing.open(key, move || ViewHands::Desktop(stage.desktop_hands()));
        };
        window.open();
        running.pipeline.video.open();
        let (identity, geometry, asks) = (window.identity, window.geometry.clone(), self.asks.clone());
        running.icon = Some(Icon::new(identity, self.asks.clone()));
        self.threads.typing.open(key, move || {
            let reports = Box::new(move |report| drop(asks.send(Ask::Report(key, report))));
            ViewHands::Window(stage.window_hands(identity, geometry, reports))
        });
    }
}
