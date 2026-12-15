//! The windows the viewer can choose from.

use super::super::newest::Newest;
use super::{Standby, Views};
use crate::stage::Listed;
use macremote_proto::{Message, Name, Size, WindowHandle, WindowInfo, MAX_WINDOWS};

use std::sync::Arc;

/// Reading the windows takes its time, so not more often than this.
const EVERY_MS: u64 = 100;

#[derive(Default)]
pub struct Listing {
    /// The newest request, while it has no answer. The ones before it get none.
    wanted: Option<u32>,
    /// The last one answered, and when.
    last: Option<(u32, u64)>,
    /// At most one list waits to be sent.
    saying: Arc<Newest>,
}

impl Listing {
    pub fn is_wanted(&self) -> bool {
        self.wanted.is_some()
    }
}

impl Views {
    pub fn list(&mut self, request: u32) {
        self.listing.wanted = Some(request);
        self.answer_list();
    }

    /// Answers the newest request if it is time to.
    pub fn answer_list(&mut self) {
        let Listing { wanted: Some(request), last, saying } = &self.listing else { return };
        let (now, request) = (self.context.now_ms(), *request);
        if saying.waits() || last.is_some_and(|(_, at)| now - at < EVERY_MS) {
            return;
        }
        (self.listing.wanted, self.listing.last) = (None, Some((request, now)));
        self.say_list(request);
    }

    /// The screen has been locked: a list that still waits gives nothing away.
    pub fn withdraw_list(&mut self) {
        if let Some((request, _)) = self.listing.last.filter(|_| self.listing.saying.waits()) {
            self.say_list(request);
        }
    }

    fn say_list(&mut self, request: u32) {
        // Not only what the last tick saw: what lies behind the lock screen is
        // not read, let alone sent.
        let locked = self.locked || self.context.stage.is_locked();
        let closed = locked || matches!(self.standby, Standby::On(..));
        let listed = if closed { Vec::new() } else { self.context.stage.windows() };
        let windows: Vec<WindowInfo> =
            listed.iter().take(MAX_WINDOWS).filter_map(|window| self.offer(window)).collect();
        let open: Vec<_> = self.running.values().filter_map(|running| running.pipeline.window.as_ref()).collect();
        if !closed {
            // A handle lasts until a list without its window, unless that is open.
            self.handles.keep(|window| {
                listed.iter().any(|listed| listed.identity == *window)
                    || open.iter().any(|open| open.identity == *window)
            });
        }
        self.listing.saying.say(&self.context.queue, &Message::Windows { request, locked, windows });
    }

    fn offer(&mut self, window: &Listed) -> Option<WindowInfo> {
        let points = Size::new(window.size.width.round() as u32, window.size.height.round() as u32)?;
        let handle = WindowHandle(self.handles.of(window.identity));
        Some(WindowInfo { handle, app: Name::new(&window.app), title: Name::new(&window.title), points })
    }
}
