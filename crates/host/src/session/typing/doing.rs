//! The input thread: carries out what it is given, in order.

use super::super::coming::{may_paste, Coming, WAIT_AT_MOST};
use super::super::hands::{Wanted, WindowHands, KEYS_WAIT};
use super::life::Life;
use super::waiting::Waiting;
use super::{Event, Happened, Typed, ViewHands};
use macremote_proto::{InputEvent, ViewKey, WindowEvent, WindowInput};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often the hands of windows look whether these take input now.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// What a busy app has kept from being done for this long is not done any more:
/// the user has seen that nothing happened, and may have tried again. Keys and
/// clicks wait for longer, `KEYS_WAIT`, as the hands give up all keys that follow
/// one that they have to give up.
const TOO_LATE: Duration = Duration::from_secs(1);
/// After so long without an event the user is not typing.
const QUIET: Duration = Duration::from_secs(2);
/// A paste that took longer than this did wait for its text.
const WAITED: Duration = Duration::from_millis(10);

pub(super) struct Doing {
    stretch: Arc<AtomicU64>,
    coming: Arc<Coming>,
    waiting: Waiting,
    views: BTreeMap<ViewKey, ViewHands>,
    lives: BTreeMap<ViewKey, Arc<Life>>,
    focused: Option<ViewKey>,
    /// When something was last done for the view with the focus, or the session
    /// began: the first thing a user does is as likely as the next.
    busy: Instant,
    /// What came before this moment waited for the text of a paste, which is no
    /// reason to drop it.
    excused: Option<Instant>,
}

impl ViewHands {
    fn let_go(&mut self) {
        match self {
            ViewHands::Desktop(hands) => hands.let_go(),
            ViewHands::Window(hands) => hands.let_go(),
        }
    }
}

impl Event {
    fn may_paste(&self) -> bool {
        match self {
            Event::Desktop(InputEvent::Key { down, flags, .. })
            | Event::Window(WindowInput { event: WindowEvent::Key { down, flags, .. }, .. }) => {
                may_paste(*down, *flags)
            }
            _ => false,
        }
    }
}

impl Doing {
    pub fn new(stretch: Arc<AtomicU64>, coming: Arc<Coming>) -> Doing {
        Doing {
            stretch,
            coming,
            waiting: Waiting::default(),
            views: BTreeMap::new(),
            lives: BTreeMap::new(),
            focused: None,
            busy: Instant::now(),
            excused: None,
        }
    }

    /// Until the reader thread and the session's loop are gone, or the session
    /// is over.
    pub fn go_on(mut self, typed: Receiver<Typed>) {
        let mut next_look = Instant::now();
        loop {
            let windows = self.views.values().any(|hands| matches!(hands, ViewHands::Window(_)));
            typed.try_iter().for_each(|typed| self.waiting.push(typed));
            match self.waiting.pop() {
                Some(typed) => {
                    if !self.take(typed) {
                        break;
                    }
                }
                None => {
                    let next = if windows {
                        typed.recv_timeout(next_look.saturating_duration_since(Instant::now()))
                    } else {
                        typed.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    };
                    match next {
                        Ok(typed) => {
                            self.waiting.push(typed);
                            continue;
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            }
            // Also while events keep coming.
            if windows && Instant::now() >= next_look {
                self.look();
                next_look = Instant::now() + LOOK_EVERY;
            }
        }
        self.views.values_mut().for_each(ViewHands::let_go);
    }

    /// Returns false once the session is over.
    fn take(&mut self, typed: Typed) -> bool {
        match typed {
            Typed::Event(happened) => return self.event(happened),
            Typed::Resize(view, request, points) => {
                self.for_window(view, self.wanted_now(), |hands| hands.resize(request, points));
            }
            Typed::Menus(view, request) => self.for_window(view, self.wanted_now(), |hands| hands.menus(request)),
            Typed::PressMenu(view, request, path, title) => {
                self.for_window(view, self.wanted_now(), |hands| hands.press_menu(request, &path, title.as_str()));
            }
            Typed::Open(when, view, life, hands) => {
                self.lives.insert(view, life);
                self.views.insert(view, hands());
                if self.focused == Some(view) {
                    self.focus_gained(when);
                }
            }
            Typed::Close(view) => {
                self.lives.remove(&view);
                if let Some(mut hands) = self.views.remove(&view) {
                    hands.let_go();
                }
            }
            Typed::Focus(when, view, done) => {
                if let Some(hands) = self.focused.and_then(|before| self.views.get_mut(&before)) {
                    hands.let_go();
                }
                drop(done);
                self.focused = view;
                self.focus_gained(when);
            }
            Typed::LetGo(done) => {
                self.views.values_mut().for_each(ViewHands::let_go);
                drop(done);
            }
        }
        true
    }

    fn event(&mut self, Happened { stretch: when, view, event, at }: Happened) -> bool {
        let wanted = Wanted::during(&self.stretch, when);
        let (is_key, is_click) = match event {
            Event::Window(WindowInput { event: WindowEvent::Pointer { clicks, .. }, .. }) => (false, clicks > 0),
            Event::Window(WindowInput { event: WindowEvent::Key { .. }, .. }) => (true, false),
            _ => (false, false),
        };
        let waits = if is_key || is_click { KEYS_WAIT } else { TOO_LATE };
        let until = |excused: Option<Instant>| excused.map_or(at, |excused| at.max(excused)) + waits;
        // The desktop's input is carried out however long it has waited.
        let late = matches!(event, Event::Window(_)) && Instant::now() > until(self.excused);
        if wanted.still() && !late && event.may_paste() {
            let began = Instant::now();
            if !self.coming.wait(WAIT_AT_MOST, || wanted.still()) {
                return false; // it would paste something else
            }
            if began.elapsed() > WAITED {
                self.excused = Some(Instant::now());
            }
        }
        if !wanted.still() || self.focused != Some(view) {
            return true;
        }
        let nothing_after = self.waiting.is_empty();
        match (self.views.get_mut(&view), event) {
            (Some(ViewHands::Desktop(hands)), Event::Desktop(event)) => hands.act(event),
            (Some(ViewHands::Window(hands)), Event::Window(input)) => {
                hands.while_wanted(wanted);
                hands.happened(at, until(self.excused));
                // The pointer still has to get to where the user left it.
                let ends_there = nothing_after && matches!(input.event, WindowEvent::Pointer { clicks: 0, .. });
                // Of a key the hands see it, and draw more from it.
                if late && !is_key && !ends_there {
                    hands.too_late(input);
                } else {
                    hands.act(input);
                }
            }
            // Not open yet, or over already.
            _ => {}
        }
        self.busy = Instant::now();
        true
    }

    /// `when` is the stretch in which the view got the focus. If that is over it
    /// has moved on already, and no window has to come to the front for it.
    fn focus_gained(&mut self, when: u64) {
        if let Some(view) = self.focused {
            self.for_window(view, Wanted::during(&self.stretch, when), |hands| hands.focus_gained());
        }
    }

    fn look(&mut self) {
        let wanted = self.wanted_now();
        let quiet = self.waiting.is_empty() && self.busy.elapsed() >= QUIET;
        let windows: Vec<ViewKey> = self
            .views
            .iter()
            .filter(|(_, hands)| matches!(hands, ViewHands::Window(_)))
            .map(|(view, _)| *view)
            .collect();
        for view in windows {
            let focused = self.focused == Some(view);
            self.for_window(
                view,
                wanted.clone(),
                |hands| if focused { hands.look() } else { hands.look_behind(quiet) },
            );
        }
    }

    /// Does `work` with a window's hands while it is wanted and the view is
    /// open. Closing the view waits for it.
    fn for_window(&mut self, view: ViewKey, wanted: Wanted, work: impl FnOnce(&mut Box<dyn WindowHands>)) {
        let Some(life) = self.lives.get(&view).cloned() else { return };
        let Some((wanted, _busy)) = life.busy(wanted) else { return };
        if let Some(hands) = self.window(view) {
            hands.while_wanted(wanted);
            work(hands);
        }
    }

    /// What is done for no event is wanted until anything changes.
    fn wanted_now(&self) -> Wanted {
        Wanted::during(&self.stretch, self.stretch.load(SeqCst))
    }

    fn window(&mut self, view: ViewKey) -> Option<&mut Box<dyn WindowHands>> {
        match self.views.get_mut(&view)? {
            ViewHands::Window(hands) => Some(hands),
            ViewHands::Desktop(_) => None,
        }
    }
}
