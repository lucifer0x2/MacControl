//! A session with views: any number of pictures side by side, of which the
//! viewer says when each begins and ends. Nothing is captured before it asks.
//!
//! One loop looks after all of them. Whatever takes time, as finding a source
//! does, happens elsewhere, so that no view waits for another.

mod icon;
mod listing;
mod progress;
mod standby;
mod starting;
mod ticking;

use super::ask::Ask;
use super::brake::Brake;
use super::coming::Coming;
use super::context::Context;
use super::hands::Report;
use super::io::{Ends, Threads};
use super::pipeline::Pipeline;
use super::reader::{Pictures, Views as ReadViews};
use super::report::PathReporter;
use super::standby::LOOK_EVERY;
use super::typing::Typing;
use super::TICK;
use crate::adapt::Budget;
use crate::log;
use crate::stage::StaysAwake;
use crate::window::Handles;
use icon::Icon;
use listing::Listing;
use macremote_proto::{Generations, StopReason, ViewKey, DESKTOP};
use standby::Standby;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A view that runs, or is about to.
struct Running {
    key: ViewKey,
    pipeline: Pipeline,
    /// The viewer was told that it runs.
    announced: bool,
    /// Captures of a window in a row that broke before they gave a picture.
    attempts: u32,
    /// How many pictures there were when the capture last broke.
    pictures_before: u64,
    icon: Option<Icon>,
}

/// So many messages may wait to be sent before the viewer is held back.
const MOST_REPLIES: usize = 256;

struct Views {
    context: Arc<Context>,
    threads: Threads,
    asks: Sender<Ask>,
    generations: Generations,
    running: BTreeMap<u16, Running>,
    /// The last one that had the focus.
    focused: Option<ViewKey>,
    handles: Handles,
    listing: Listing,
    /// Holds the reader thread back, and what it asked that is not eased yet.
    brake: Arc<Brake>,
    answered: usize,
    budget: Budget,
    /// The display's size as the viewer knows it.
    native: (u32, u32),
    locked: bool,
    standby: Standby,
    awake: Box<dyn Send>,
    path: PathReporter,
    last_adapt: u64,
    last_state: u64,
    last_log: u64,
}

pub fn run(context: Arc<Context>, ends: Ends, asks: Sender<Ask>, asked: Receiver<Ask>) -> Result<(), String> {
    let stage = context.stage.clone();
    stage.declare_activity();
    let awake = stage.keep_awake(StaysAwake::Display);
    let native = context.display_size().ok_or("cannot read the main display's size")?;
    let locked = stage.is_locked();
    let coming = Arc::new(Coming::default());
    let typing = Typing::without_views(coming.clone()).map_err(|e| e.to_string())?;
    let brake = Arc::new(Brake::default());
    let pictures = {
        let (asks, brake) = (asks.clone(), brake.clone());
        move |typing: &Arc<Typing>| Pictures::Views(ReadViews::new(typing.clone(), asks, brake))
    };
    let threads = Threads::spawn(ends, &context, coming, typing, pictures, asks.clone()).map_err(|e| e.to_string())?;
    let video = context.options.video.describe();
    log::info(&format!("session started: no view yet, locked={locked}, video as {video}"));
    let mut views = Views {
        budget: Budget::new(0, context.options.fixed_bitrate),
        context,
        threads,
        asks,
        generations: Generations::default(),
        running: BTreeMap::new(),
        focused: None,
        handles: Handles::new(),
        listing: Listing::default(),
        brake,
        answered: 0,
        native,
        locked,
        standby: Standby::Off,
        awake,
        path: PathReporter::default(),
        last_adapt: 0,
        last_state: 0,
        last_log: 0,
    };
    views.hello();
    views.suspend_clipboard();
    views.go_on(&asked);
    views.end();
    log::info("session ended");
    Ok(())
}

impl Views {
    /// Until the connection is over.
    fn go_on(&mut self, asked: &Receiver<Ask>) {
        let mut next_tick = Instant::now();
        while !self.threads.closed() {
            match asked.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
                Ok(Ask::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(ask) => {
                    let resumes = matches!(ask, Ask::Resume);
                    self.take(ask);
                    self.progress();
                    // The wait may have become too long by what was asked.
                    let wait = if resumes { Duration::ZERO } else { self.pause_between_ticks() };
                    next_tick = next_tick.min(Instant::now() + wait);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.ease_brake();
            // Also while asks keep coming.
            if Instant::now() >= next_tick {
                self.tick();
                next_tick = Instant::now() + self.pause_between_ticks();
            }
        }
    }

    fn pause_between_ticks(&self) -> Duration {
        match self.standby {
            Standby::On(..) if !self.listing.is_wanted() => LOOK_EVERY,
            _ => TICK,
        }
    }

    /// The viewer may go on asking once it is clear that it takes the answers.
    fn ease_brake(&mut self) {
        if self.answered > 0 && self.context.queue.messages() < MOST_REPLIES {
            self.brake.ease(std::mem::take(&mut self.answered));
        }
    }

    fn take(&mut self, ask: Ask) {
        let now = self.context.now_ms();
        // Not what comes from the host itself.
        self.answered += usize::from(!matches!(ask, Ask::Report(..) | Ask::Look | Ask::End));
        match ask {
            Ask::Start(start, remote) => self.start(start, remote),
            Ask::Stop(key) => self.stop_asked(key),
            // While the viewer's user is in another app everything stays as it is.
            Ask::Focus(None) => {}
            Ask::Focus(Some(key)) => {
                self.focused = Some(key);
                self.budget.focus(now, Some(key.view));
                self.follow_focus();
                self.share_out();
            }
            Ask::List { request } => self.list(request),
            Ask::Report(key, Report::Closed) => {
                if self.running.get(&key.view).is_some_and(|running| running.key == key) {
                    self.stop(key, StopReason::SourceClosed);
                }
            }
            Ask::Report(key, report) => {
                let running = self.running.get_mut(&key.view).filter(|running| running.key == key);
                if let Some(window) = running.and_then(|running| running.pipeline.window.as_mut()) {
                    window.report(now, report);
                }
            }
            Ask::Pause { lock_screen, clipboard_sent } => self.pause(lock_screen, clipboard_sent),
            Ask::Resume => self.resume(),
            Ask::Look | Ask::End => {}
        }
    }

    /// The focused view's video goes before the others'.
    fn follow_focus(&self) {
        let focused = self.focused.map(|key| key.view);
        self.context.queue.focus(focused);
        for (view, running) in &self.running {
            running.pipeline.video.shipping.lane.set_focused(Some(*view) == focused);
        }
    }

    /// Every view runs at what the budget has for it now.
    fn share_out(&mut self) {
        for (view, running) in &mut self.running {
            if let Some(target) = self.budget.target(*view) {
                running.pipeline.apply(target);
            }
        }
    }

    /// Behind a lock screen that the viewer does not even see, the clipboard is
    /// nobody's business. With Desktop on it stays in use, as it always was.
    fn suspend_clipboard(&self) {
        self.threads.clipboard.suspend(self.locked && !self.running.contains_key(&DESKTOP));
    }

    fn end(mut self) {
        self.brake.release();
        let keys: Vec<ViewKey> = self.running.values().map(|running| running.key).collect();
        for key in keys {
            self.finish(key);
        }
        drop(self.awake);
        self.threads.finish();
    }
}
