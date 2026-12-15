//! Whether an event for a window would reach it right now, and where.
//!
//! Events are posted for the whole Mac, not to a window, so the check has to
//! come directly before. What can still change between the check and the
//! delivery is the gap that is left; nothing else may be done in it. So the last
//! question is always who gets the event, and the one before it whether the
//! screen is locked: nothing for a window may end up on the lock screen.
//!
//! Apps answer some of the questions, and may take their time. After each of
//! those it is asked whether to go on, and at the very end once more whether
//! the event is still wanted, which takes no time.

use super::access::{Focus, KeysGo};
use super::desktop::Desktop;
use super::geometry::{Point, Rect, Size};
use super::handle::{Identity, Standing};
use super::refusal::Refusal;
use super::server::{cursor_layer, menu_layer, Shown};
use macremote_proto::{Control, ViewOnly};
use std::time::Duration;

/// The window a view shows, as of the picture the viewer has been told about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub identity: Identity,
    /// Counts the sizes the window has had; pointer events carry the one they mean.
    pub geometry: u32,
    /// The window's size in points in that geometry.
    pub size: Size,
}

impl Target {
    /// The window as it is now. For opening it, after an unlock, and once it has
    /// a new size, then with the next `geometry`.
    pub fn of(identity: Identity, geometry: u32, desktop: &impl Desktop) -> Result<Target, Refusal> {
        unlocked(desktop)?;
        Ok(Target { identity, geometry, size: there(&identity, desktop)?.window.bounds.size() })
    }
}

/// Where a pointer event goes: the point, and the window's place it was worked
/// out from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub at: Point,
    pub window: Rect,
}

/// How long a raised window may take to be in front, all questions included.
const RAISE_AT_MOST: Duration = Duration::from_millis(500);
const RAISE_LOOK: Duration = Duration::from_millis(10);

/// What a window may be asked to be, in points.
const SIZES: std::ops::RangeInclusive<f64> = 1.0..=16_384.0;

/// Whether this key, pressed now, would go to the window. Its size does not
/// matter: an app may change that while one types.
pub fn key(window: &Identity, code: u16, flags: u32, desktop: &impl Desktop) -> Result<(), Refusal> {
    takes_keys(window, Control::ViewOnly(ViewOnly::Menu).takes_key(code, flags), desktop)
}

fn takes_keys(window: &Identity, also_into_a_menu: bool, desktop: &impl Desktop) -> Result<(), Refusal> {
    let place = there(window, desktop)?;
    let focus = place.focus(window, desktop)?;
    if !also_into_a_menu && place.has_menu(desktop) {
        return Err(Refusal::Menu);
    }
    unlocked(desktop)?;
    if focus == Focus::OtherWindow {
        return Err(Refusal::OtherWindow);
    }
    // Last, and in one question, where a key goes now: the user changes apps
    // more often than anything else, and a window of the same app or a menu
    // may have taken the keys since the app was asked above.
    match desktop.keys_go_to(window)? {
        KeysGo::ToWindow => {}
        KeysGo::ToMenu if also_into_a_menu => {}
        KeysGo::ToMenu => return Err(Refusal::Menu),
        KeysGo::ToOtherWindow => return Err(Refusal::OtherWindow),
        KeysGo::ToOtherApp => return Err(Refusal::OtherApp),
    }
    wanted(desktop)
}

/// The last word before an event is posted. Time no longer matters then: the
/// answers are there.
fn wanted(desktop: &impl Desktop) -> Result<(), Refusal> {
    match desktop.go_on() {
        Err(Refusal::Unwanted) => Err(Refusal::Unwanted),
        _ => Ok(()),
    }
}

/// Where a pointer event at 0..1 across the window goes, if the window is what
/// is there. For clicks, moves and scrolling alike.
pub fn pointer(target: &Target, geometry: u32, x: f32, y: f32, desktop: &impl Desktop) -> Result<Spot, Refusal> {
    if geometry != target.geometry {
        return Err(Refusal::Stale);
    }
    let place = there(&target.identity, desktop)?;
    let window = place.window.bounds;
    if !window.size().is_about(target.size) {
        return Err(Refusal::Stale);
    }
    // Wherever the keyboard is: a click may go to a window in the back.
    place.focus(&target.identity, desktop)?;
    let at = window.at(x, y).ok_or(Refusal::Nonsense)?;
    place.in_front(at, desktop)?;
    Ok(Spot { at, window })
}

/// `pointer` for a press: a covered window is brought to the front for it.
pub fn press(target: &Target, geometry: u32, x: f32, y: f32, desktop: &impl Desktop) -> Result<Spot, Refusal> {
    raised(&target.identity, desktop, || pointer(target, geometry, x, y, desktop))
}

/// `pointer` while a button is held that was pressed in the window. `frame` is
/// what the position counts in: from where the window was then, as it may move
/// along with the pointer, and in the size that the viewer saw. Positions outside
/// are brought to its edge.
pub fn drag(window: &Identity, frame: Rect, x: f32, y: f32, desktop: &impl Desktop) -> Result<Point, Refusal> {
    let place = there(window, desktop)?;
    let at = frame.at(x, y).ok_or(Refusal::Nonsense)?;
    place.in_front(at, desktop)?;
    Ok(at)
}

/// Where the window is now. No app is asked.
pub fn place(window: &Identity, desktop: &impl Desktop) -> Result<Rect, Refusal> {
    Ok(there(window, desktop)?.window.bounds)
}

/// Brings the window to the front and gives it the keyboard, unless it has it.
pub fn bring_forward(window: &Identity, desktop: &impl Desktop) -> Result<(), Refusal> {
    raised(window, desktop, || takes_keys(window, false, desktop))
}

/// Asks for a size in points and says which one the window has right after: the
/// app may make something else of it, or nothing, and may take a while. It does
/// not grow off the main display.
pub fn resize(window: &Identity, to: Size, desktop: &impl Desktop) -> Result<Size, Refusal> {
    if !SIZES.contains(&to.width) || !SIZES.contains(&to.height) {
        return Err(Refusal::Nonsense);
    }
    let bounds = controllable(window, desktop)?;
    Ok(desktop.resize(window, bounds.room_for(to, desktop.main_display()))?)
}

/// Whether the window takes input at all, whatever is in front of it or has the
/// keyboard now. Returns its place.
pub fn controllable(window: &Identity, desktop: &impl Desktop) -> Result<Rect, Refusal> {
    unlocked(desktop)?;
    let place = there(window, desktop)?;
    place.focus(window, desktop)?;
    if place.has_menu(desktop) {
        return Err(Refusal::Menu);
    }
    Ok(place.window.bounds)
}

/// `controllable`, and whether the window has the keyboard. Does nothing about
/// it, unlike `bring_forward`.
pub fn has_keyboard(window: &Identity, desktop: &impl Desktop) -> Result<(), Refusal> {
    unlocked(desktop)?;
    takes_keys(window, false, desktop)
}

fn unlocked(desktop: &impl Desktop) -> Result<(), Refusal> {
    if desktop.locked() {
        Err(Refusal::Locked)
    } else {
        Ok(())
    }
}

fn raised<T>(window: &Identity, desktop: &impl Desktop, check: impl Fn() -> Result<T, Refusal>) -> Result<T, Refusal> {
    let mut outcome = check();
    if !matches!(outcome, Err(refusal) if refusal.is_about_order()) {
        return outcome;
    }
    let until = desktop.now() + RAISE_AT_MOST;
    wanted(desktop)?;
    desktop.raise(window)?;
    while desktop.now() < until {
        wanted(desktop)?;
        outcome = check();
        if !matches!(outcome, Err(refusal) if refusal.is_about_order()) {
            break;
        }
        desktop.wait(RAISE_LOOK);
    }
    outcome
}

/// A window that is there, and what was in front of it at that moment.
struct Place {
    window: Shown,
    in_front: Vec<Shown>,
}

fn there(identity: &Identity, desktop: &impl Desktop) -> Result<Place, Refusal> {
    desktop.go_on()?; // before any app is asked, also after another question
    let mut in_front = desktop.down_to(identity.window);
    // Whatever is said about what is behind it does not matter.
    let index = in_front.iter().position(|shown| shown.id == identity.window);
    let window = index.map(|index| in_front[index]);
    in_front.truncate(index.unwrap_or(0));
    match (identity.standing(window.as_ref(), desktop.started(identity.pid)), window) {
        (Standing::There, Some(window)) => Ok(Place { window, in_front }),
        (Standing::Replaced, _) => Err(Refusal::Replaced),
        _ => Err(Refusal::Gone),
    }
}

impl Place {
    fn of_the_app(&self) -> impl Iterator<Item = &Shown> {
        self.in_front.iter().filter(|shown| shown.pid == self.window.pid)
    }

    /// Which window of the app has the keys, if it is not a dialog.
    fn focus(&self, window: &Identity, desktop: &impl Desktop) -> Result<Focus, Refusal> {
        // A sheet belongs to the app and lies in front of its window.
        let sheet_possible = self.of_the_app().next().is_some();
        match desktop.focus(window, sheet_possible)? {
            Focus::Dialog => Err(Refusal::Dialog),
            focus => desktop.go_on().map(|()| focus),
        }
    }

    fn has_menu(&self, desktop: &impl Desktop) -> bool {
        self.of_the_app().any(|shown| shown.layer == menu_layer() && desktop.is_menu(shown))
    }

    /// Whether a click at `at` would go to the window. The last question before
    /// a pointer event: where the window server does not say, the order of the
    /// windows as it is then.
    fn in_front(&self, at: Point, desktop: &impl Desktop) -> Result<(), Refusal> {
        unlocked(desktop)?;
        let front = desktop.hit(at).or_else(|| frontmost(&desktop.down_to(self.window.id), at));
        if front == Some(self.window.id) {
            wanted(desktop)
        } else if self.has_menu(desktop) {
            Err(Refusal::Menu)
        } else {
            Err(Refusal::Covered)
        }
    }
}

/// The window in front at `at` of `windows`, front to back, going by the order
/// alone: everything counts that is not entirely see-through. This takes
/// overlays that let clicks through for a cover, so it is only for when the
/// window server does not say.
fn frontmost(windows: &[Shown], at: Point) -> Option<u32> {
    let visible = |shown: &&Shown| shown.alpha > 0.0 && shown.layer != cursor_layer();
    windows.iter().filter(visible).find(|shown| shown.bounds.contains(at)).map(|shown| shown.id)
}

#[cfg(test)]
mod tests;
