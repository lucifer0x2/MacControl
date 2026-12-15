//! How long to go on asking apps about a window. They answer when they like, and
//! what an answer was wanted for may be over by then.

use super::access::{Focus, KeysGo, Unmatched};
use super::desktop::Desktop;
use super::geometry::{Point, Rect, Size};
use super::handle::Identity;
use super::process::Started;
use super::refusal::Refusal;
use super::server::Shown;
use macremote_proto::MenuItem;
use std::cell::RefCell;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

/// Whether what is being done for the viewer still counts: only as long as the
/// stretch lasts that it belongs to, and the view it is for is open. Costs
/// nothing to ask.
#[derive(Debug, Clone)]
pub struct Wanted {
    stretch: Arc<AtomicU64>,
    of: u64,
    open: Option<Arc<AtomicBool>>,
}

impl Wanted {
    /// While `stretch` is `of`.
    pub fn during(stretch: &Arc<AtomicU64>, of: u64) -> Wanted {
        Wanted { stretch: stretch.clone(), of, open: None }
    }

    /// And while `open` says so.
    pub fn while_open(self, open: &Arc<AtomicBool>) -> Wanted {
        Wanted { open: Some(open.clone()), ..self }
    }

    pub fn still(&self) -> bool {
        self.stretch.load(SeqCst) == self.of && self.open.as_ref().is_none_or(|open| open.load(SeqCst))
    }
}

/// For good.
impl Default for Wanted {
    fn default() -> Wanted {
        Wanted::during(&Arc::default(), 0)
    }
}

#[derive(Debug, Clone)]
pub struct Limit {
    pub wanted: Wanted,
    /// On the clock of the `Desktop` it is for.
    pub until: Duration,
}

/// None at all.
impl Default for Limit {
    fn default() -> Limit {
        Limit { wanted: Wanted::default(), until: Duration::MAX }
    }
}

/// A Mac that is only asked within a limit, see `Desktop::go_on`.
pub struct Limited<D> {
    desktop: D,
    limit: RefCell<Limit>,
}

impl<D: Desktop> Limited<D> {
    pub fn new(desktop: D) -> Limited<D> {
        Limited { desktop, limit: RefCell::default() }
    }

    /// From now on, for so long at most and only while it is wanted.
    pub fn allow(&self, wanted: &Wanted, time: Duration) {
        let limit = Limit { wanted: wanted.clone(), until: self.desktop.now() + time };
        self.desktop.limit(&limit);
        *self.limit.borrow_mut() = limit;
    }
}

impl<D> Deref for Limited<D> {
    type Target = D;
    fn deref(&self) -> &D {
        &self.desktop
    }
}

/// For tests that set up what it finds.
#[cfg(test)]
impl<D> std::ops::DerefMut for Limited<D> {
    fn deref_mut(&mut self) -> &mut D {
        &mut self.desktop
    }
}

impl<D: Desktop> Desktop for Limited<D> {
    fn go_on(&self) -> Result<(), Refusal> {
        let limit = self.limit.borrow();
        if !limit.wanted.still() {
            Err(Refusal::Unwanted)
        } else if self.desktop.now() >= limit.until {
            Err(Refusal::NoAnswer)
        } else {
            Ok(())
        }
    }

    fn locked(&self) -> bool {
        self.desktop.locked()
    }
    fn started(&self, pid: i32) -> Option<Started> {
        self.desktop.started(pid)
    }
    fn down_to(&self, window: u32) -> Vec<Shown> {
        self.desktop.down_to(window)
    }
    fn hit(&self, at: Point) -> Option<u32> {
        self.desktop.hit(at)
    }
    fn focus(&self, window: &Identity, sheet_possible: bool) -> Result<Focus, Unmatched> {
        self.desktop.focus(window, sheet_possible)
    }
    fn keys_go_to(&self, window: &Identity) -> Result<KeysGo, Unmatched> {
        self.desktop.keys_go_to(window)
    }
    fn keyboard(&self) -> Option<i32> {
        self.desktop.keyboard()
    }
    fn is_menu(&self, popup: &Shown) -> bool {
        self.desktop.is_menu(popup)
    }
    fn still_has(&self, window: &Identity) -> Option<bool> {
        self.desktop.still_has(window)
    }
    fn menus(&self, window: &Identity) -> Result<Vec<MenuItem>, Unmatched> {
        self.desktop.menus(window)
    }
    fn press_menu(&self, window: &Identity, path: &[u16], title: &str) -> Result<bool, Unmatched> {
        self.desktop.press_menu(window, path, title)
    }
    fn main_display(&self) -> Rect {
        self.desktop.main_display()
    }
    fn raise(&self, window: &Identity) -> Result<(), Unmatched> {
        self.desktop.raise(window)
    }
    fn resize(&self, window: &Identity, to: Size) -> Result<Size, Unmatched> {
        self.desktop.resize(window, to)
    }
    fn now(&self) -> Duration {
        self.desktop.now()
    }
    fn wait(&self, time: Duration) {
        self.desktop.wait(time);
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, World};
    use super::*;

    #[test]
    fn a_limit_is_reached_by_time_or_by_what_comes_next() {
        let limited = Limited::new(Fake::new(World::new()));
        assert_eq!(limited.go_on(), Ok(()), "none at first");
        let stretch = Arc::new(AtomicU64::new(3));
        limited.allow(&Wanted::during(&stretch, 3), Duration::from_millis(500));
        limited.pass(Duration::from_millis(499));
        assert_eq!(limited.go_on(), Ok(()));
        limited.pass(Duration::from_millis(1));
        assert_eq!(limited.go_on(), Err(Refusal::NoAnswer));
        limited.allow(&Wanted::during(&stretch, 3), Duration::from_millis(500));
        stretch.store(4, SeqCst);
        assert_eq!(limited.go_on(), Err(Refusal::Unwanted));
    }

    #[test]
    fn what_is_done_for_a_view_ends_with_it() {
        let (stretch, open) = (Arc::new(AtomicU64::new(3)), Arc::new(AtomicBool::new(true)));
        let wanted = Wanted::during(&stretch, 3).while_open(&open);
        assert!(wanted.still());
        open.store(false, SeqCst);
        assert!(!wanted.still() && Wanted::during(&stretch, 3).still(), "the stretch goes on");
    }
}
