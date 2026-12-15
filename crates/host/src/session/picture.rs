//! Keeps the capture of one picture going: the system may stop it, and the
//! display it shows may stop being the main one, as when a sleeping display
//! wakes and the virtual one that stood in for it goes away.
//!
//! Finding the source and starting its capture can take seconds each, so both
//! happen on threads of their own, and `poll` says how far they are. Between
//! the two the session decides at which size the capture starts. An earlier
//! capture of the same view may still be at it; this one then waits its turn.

use super::gate::Gate;
use super::later::Later;
use super::turns::{Turn, Turns};
use crate::stage::{CaptureConfig, Captured, Found, PictureSink, Problem, Shot, Stage, Subject, Surface};
use std::sync::Arc;

const RETRY_MS: u64 = 2_000;

/// How far a capture is.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Nothing new.
    Nothing,
    /// The source is there and has this size: `begin` is next.
    Found(Surface),
    /// The capture runs.
    Began,
    Failed(Problem),
}

/// What a look-up ends with. The turn goes on until the capture has begun.
type Answer = (Result<Box<dyn Found>, Problem>, Turn);

enum Now {
    Off,
    /// The source is to be looked up, once it is this view's turn.
    Due,
    Finding(Later<Answer>),
    Found(Box<dyn Found>, Turn),
    Beginning(Later<Result<Box<dyn Captured>, Problem>>, Open, CaptureConfig),
    On {
        capture: Box<dyn Captured>,
        _open: Open,
    },
}

/// Lets the pictures of one capture through for as long as it exists.
struct Open(Arc<Gate>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub struct Picture {
    stage: Arc<dyn Stage>,
    subject: Subject,
    sink: Arc<dyn Fn(&Shot) + Send + Sync>,
    /// Called when `poll` has something to say.
    wake: Arc<dyn Fn() + Send + Sync>,
    turns: Turns,
    view: u16,
    now: Now,
    /// What the capture that is being begun is to have as soon as it runs.
    wanted: Option<CaptureConfig>,
    /// The main display when the source was last looked up.
    display: u32,
    last_try_ms: Option<u64>,
    /// A capture has run before.
    begun: bool,
    /// `stop` was called, and the capture has not come back since.
    away: bool,
}

impl Picture {
    /// Nothing happens before `find`.
    pub fn new(
        stage: Arc<dyn Stage>,
        subject: Subject,
        sink: impl Fn(&Shot) + Send + Sync + 'static,
        wake: impl Fn() + Send + Sync + 'static,
        (turns, view): (Turns, u16),
    ) -> Picture {
        let display = stage.display_id();
        let (sink, wake) = (Arc::new(sink), Arc::new(wake));
        Picture {
            stage,
            subject,
            sink,
            wake,
            turns,
            view,
            now: Now::Off,
            wanted: None,
            display,
            last_try_ms: None,
            begun: false,
            away: false,
        }
    }

    /// Ends what is captured now, if anything, and looks the source up.
    pub fn find(&mut self, now_ms: u64) {
        self.last_try_ms = Some(now_ms);
        self.now = Now::Off;
        self.now = self.look_up();
    }

    fn look_up(&mut self) -> Now {
        let Some(turn) = self.turns.take(self.view) else { return Now::Due };
        self.display = self.stage.display_id();
        let (stage, subject, wake) = (self.stage.clone(), self.subject, self.wake.clone());
        Now::Finding(Later::run("find", move || (stage.find(&subject), turn), move || wake()))
    }

    /// Starts the capture of what `find` has found.
    pub fn begin(&mut self, config: CaptureConfig) {
        let Now::Found(found, turn) = std::mem::replace(&mut self.now, Now::Off) else { return };
        let gate = Arc::new(Gate::open());
        let (pass, sink, wake) = (gate.clone(), self.sink.clone(), self.wake.clone());
        let sink: PictureSink = Box::new(move |shot| pass.pass(|| sink(shot)));
        let start = move || {
            let started = found.start(config, sink);
            drop(turn);
            started
        };
        let beginning = Later::run("capture", start, move || wake());
        self.wanted = None;
        self.now = Now::Beginning(beginning, Open(gate), config);
    }

    /// What has come of `find` or `begin` since the last call.
    pub fn poll(&mut self) -> Step {
        self.step(false)
    }

    /// The same, but waits for it.
    pub fn wait(&mut self) -> Step {
        self.step(true)
    }

    fn step(&mut self, wait: bool) -> Step {
        fn result<T: Send + 'static>(later: &Later<T>, wait: bool) -> Option<Option<T>> {
            if wait {
                Some(later.wait())
            } else {
                later.look()
            }
        }
        let ended = || Problem::Failed("the thread for it has ended".into());
        if matches!(self.now, Now::Due) {
            self.now = self.look_up();
        }
        let (step, now) = match std::mem::replace(&mut self.now, Now::Off) {
            Now::Finding(later) => match result(&later, wait) {
                None => (Step::Nothing, Now::Finding(later)),
                Some(None) => (Step::Failed(ended()), Now::Off),
                Some(Some((Err(problem), _))) => (Step::Failed(problem), Now::Off),
                Some(Some((Ok(found), turn))) => (Step::Found(found.surface()), Now::Found(found, turn)),
            },
            Now::Beginning(later, open, config) => match result(&later, wait) {
                None => (Step::Nothing, Now::Beginning(later, open, config)),
                Some(None) => (Step::Failed(ended()), Now::Off),
                Some(Some(Err(problem))) => (Step::Failed(problem), Now::Off),
                Some(Some(Ok(capture))) => {
                    if let Some(wanted) = self.wanted.take().filter(|wanted| *wanted != config) {
                        capture.reconfigure(wanted);
                    }
                    if !std::mem::replace(&mut self.begun, true) {
                        // The first one is no retry: if it breaks, the next is due at once.
                        self.last_try_ms = None;
                    }
                    (Step::Began, Now::On { capture, _open: open })
                }
            },
            now => (Step::Nothing, now),
        };
        self.now = now;
        step
    }

    pub fn reconfigure(&mut self, config: CaptureConfig) {
        match &self.now {
            Now::On { capture, .. } => capture.reconfigure(config),
            _ => self.wanted = Some(config),
        }
    }

    /// Captures nothing until `find`, which is due at once. Once this returns
    /// no picture comes any more.
    pub fn stop(&mut self) {
        self.now = Now::Off;
        self.last_try_ms = None;
        self.away = true;
    }

    pub fn runs(&self) -> bool {
        matches!(self.now, Now::On { .. }) && !self.lost()
    }

    /// Nothing is captured, or the wrong display.
    fn lost(&self) -> bool {
        match &self.now {
            Now::Off => true,
            Now::On { capture, .. } => {
                capture.stopped() || (self.subject == Subject::Display && self.display != self.stage.display_id())
            }
            Now::Due | Now::Finding(_) | Now::Found(..) | Now::Beginning(..) => false,
        }
    }

    /// Whether another `find` is due.
    pub fn broken(&self, now_ms: u64) -> bool {
        self.lost() && self.last_try_ms.is_none_or(|last| now_ms - last >= RETRY_MS)
    }

    /// Whether the capture runs again after `stop`, however many tries that
    /// took. Says so once.
    pub fn came_back(&mut self) -> bool {
        let back = self.away && self.runs();
        self.away &= !back;
        back
    }

    pub fn display(&self) -> u32 {
        self.display
    }
}

#[cfg(test)]
mod tests;
