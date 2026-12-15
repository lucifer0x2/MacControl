//! What has to be known about this Mac before an event may go to a window, and
//! the little that is done to one. A trait, so that the rules in `aim` can be
//! tried on windows that move, close and lose the focus at the worst moment.

use super::access::{self, Access, Focus, KeysGo, Unmatched};
use super::ax::{self, Trouble};
use super::geometry::{Point, Rect, Size};
use super::handle::Identity;
use super::limit::Limit;
use super::process::{self, Started};
use super::refusal::Refusal;
use super::server::{self, Shown};
use super::silence::{Silence, SYSTEM};
use crate::lock;
use macremote_proto::MenuItem;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

pub trait Desktop {
    fn locked(&self) -> bool;
    /// When the process with this number started, if there is one.
    fn started(&self, pid: i32) -> Option<Started>;
    /// The window and everything in front of it, front to back, at one moment.
    fn down_to(&self, window: u32) -> Vec<Shown>;
    /// The window that a click at this point would go to, if that can be told.
    fn hit(&self, at: Point) -> Option<u32>;
    /// Which of its app's windows is the one to type in. `sheet_possible`:
    /// something of the same app is in front of the window.
    fn focus(&self, window: &Identity, sheet_possible: bool) -> Result<Focus, Unmatched>;
    /// The process that typed keys go to, if that can be told.
    fn keyboard(&self) -> Option<i32>;
    /// Where a key typed now would go, in one question: the app and its window
    /// with the focus, or an open menu.
    fn keys_go_to(&self, window: &Identity) -> Result<KeysGo, Unmatched>;
    /// Whether a window on the level of menus is one, see `access::is_menu`.
    fn is_menu(&self, popup: &Shown) -> bool;
    fn main_display(&self) -> Rect;
    /// Asks for the window to come to the front with the keyboard.
    fn raise(&self, window: &Identity) -> Result<(), Unmatched>;
    /// Asks for a size in points and returns what it became.
    fn resize(&self, window: &Identity, to: Size) -> Result<Size, Unmatched>;
    /// The time since some moment in the past.
    fn now(&self) -> Duration;
    fn wait(&self, time: Duration);

    /// The menus of the window's app, see `menus::read`.
    fn menus(&self, _window: &Identity) -> Result<Vec<MenuItem>, Unmatched> {
        Ok(Vec::new())
    }
    /// Chooses the item at `path` in them if it still has `title`, see
    /// `menus::press`; `false` if it is not there as it was.
    fn press_menu(&self, _window: &Identity, _path: &[u16], _title: &str) -> Result<bool, Unmatched> {
        Ok(false)
    }

    /// Whether a window that is not on screen is only out of sight: minimised,
    /// hidden with its app or on another Space. `None` if that cannot be told.
    fn still_has(&self, _window: &Identity) -> Option<bool> {
        None
    }
    /// What is asked from now on is wanted only within this limit. Whoever asks
    /// several times for one answer stops there.
    fn limit(&self, _limit: &Limit) {}
    /// Whether to ask any further, see `Limited`.
    fn go_on(&self) -> Result<(), Refusal> {
        Ok(())
    }
}

/// The Mac this runs on. Belongs to one thread; a second one needs its own.
/// `connect` has to have been called before.
pub struct Mac {
    began: Instant,
    /// The window asked about last: finding it takes several questions.
    found: RefCell<Option<(Identity, Access)>>,
    /// The window whose app said of what was found that it is gone.
    vanished: Cell<Option<Identity>>,
    silence: Silence,
    limit: RefCell<Limit>,
}

impl Default for Mac {
    fn default() -> Mac {
        Mac::new()
    }
}

impl Mac {
    pub fn new() -> Mac {
        Mac {
            began: Instant::now(),
            found: RefCell::default(),
            vanished: Cell::new(None),
            silence: Silence::default(),
            limit: RefCell::default(),
        }
    }

    /// Asks `whom` within the limit, unless it has not answered lately.
    fn ask<T>(&self, whom: i32, question: impl FnOnce() -> Result<T, Trouble>) -> Result<T, Trouble> {
        let Limit { wanted, until } = self.limit.borrow().clone();
        let until = self.began.checked_add(until).unwrap_or_else(|| Instant::now() + NO_LIMIT);
        self.silence.ask(whom, || self.now(), || ax::within(&wanted, until, question))
    }

    fn with<T>(&self, window: &Identity, ask: impl FnOnce(&Access) -> Result<T, Trouble>) -> Result<T, Unmatched> {
        let mut found = self.found.borrow_mut();
        if !found.as_ref().is_some_and(|(known, _)| known == window) {
            // Not for lack of an answer, so this is no trouble with the app.
            let mut unmatched = None;
            let access = self.ask(window.pid, || match Access::find(window, || server::looks(window.window)) {
                Ok(access) => Ok(Some(access)),
                Err(Unmatched::Trouble(trouble)) => Err(trouble),
                Err(other) => {
                    unmatched = Some(other);
                    Ok(None)
                }
            })?;
            *found = Some((*window, access.ok_or(unmatched.unwrap_or(Unmatched::Missing))?));
        }
        let (_, access) = found.as_ref().ok_or(Unmatched::Missing)?;
        let answer = self.ask(window.pid, || ask(access));
        if matches!(answer, Err(Trouble::Gone)) {
            *found = None; // the app may have another one for the same window
            self.vanished.set(Some(*window));
        }
        Ok(answer?)
    }
}

/// For want of a longer one that the clock can still count to.
const NO_LIMIT: Duration = Duration::from_secs(3600);

impl Desktop for Mac {
    fn limit(&self, limit: &Limit) {
        *self.limit.borrow_mut() = limit.clone();
    }
    fn locked(&self) -> bool {
        lock::is_locked()
    }
    fn started(&self, pid: i32) -> Option<Started> {
        process::started(pid)
    }
    fn down_to(&self, window: u32) -> Vec<Shown> {
        server::down_to(window)
    }
    fn hit(&self, at: Point) -> Option<u32> {
        server::hit(at)
    }
    fn focus(&self, window: &Identity, sheet_possible: bool) -> Result<Focus, Unmatched> {
        self.with(window, |access| access.focus(sheet_possible))
    }
    fn keyboard(&self) -> Option<i32> {
        self.ask(SYSTEM, access::keyboard).ok().flatten()
    }
    fn keys_go_to(&self, window: &Identity) -> Result<KeysGo, Unmatched> {
        // Whose silence it is if it does not answer.
        if self.keyboard() != Some(window.pid) {
            return Ok(KeysGo::ToOtherApp);
        }
        // The answer that counts, and then only what follows from it.
        match self.ask(window.pid, access::focused_element)? {
            Some(focused) if focused.pid() != Some(window.pid) => Ok(KeysGo::ToOtherApp),
            Some(focused) => self.with(window, |access| access.keys_go(&focused)),
            None => self.with(window, Access::keys_go_by_window),
        }
    }
    fn menus(&self, window: &Identity) -> Result<Vec<MenuItem>, Unmatched> {
        self.with(window, Access::menus)
    }
    fn press_menu(&self, window: &Identity, path: &[u16], title: &str) -> Result<bool, Unmatched> {
        self.with(window, |access| access.press_menu(path, title))
    }
    fn is_menu(&self, popup: &Shown) -> bool {
        // Taken for one when the app does not say.
        self.ask(popup.pid, || access::is_menu(popup)).unwrap_or(true)
    }
    fn still_has(&self, window: &Identity) -> Option<bool> {
        // Only of a window that was found before.
        let known = self.found.borrow().as_ref().is_some_and(|(known, _)| known == window);
        if !known && self.vanished.get() != Some(*window) {
            return None;
        }
        // The window server has the same to say about a window that is closed
        // and one that is minimised or hidden, so the app has to answer that it
        // is neither. It may not say anything about one on another Space, of
        // which the window server knows better.
        let minimised = match self.with(window, Access::is_minimised) {
            Ok(minimised) => minimised,
            Err(Unmatched::Missing) => false,
            Err(_) => return None, // `Gone` among them: it is looked for next time
        };
        let hidden = self.ask(window.pid, || access::is_hidden(window.pid)).ok()?;
        Some(minimised || hidden || server::is_on_any_space(window.window)?)
    }
    fn main_display(&self) -> Rect {
        server::displays().main
    }
    fn raise(&self, window: &Identity) -> Result<(), Unmatched> {
        // Another app may be in front after this, and answer.
        self.silence.forget(SYSTEM);
        self.with(window, Access::raise)
    }
    fn resize(&self, window: &Identity, to: Size) -> Result<Size, Unmatched> {
        self.with(window, |access| access.resize(to))
    }
    fn now(&self) -> Duration {
        self.began.elapsed()
    }
    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}
