//! A window as Accessibility sees it: the way to bring it to the front, to
//! tell whether it has the keyboard, and to change its size.

use super::ax::{self, Element, Trouble};
use super::geometry::{Rect, Size};
use super::handle::Identity;
use super::menus;
use super::server::Shown;
use macremote_proto::MenuItem;

/// Why there is no Accessibility window to go with one of the window server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unmatched {
    /// Several look the same, and nothing tells them apart.
    Ambiguous,
    /// The app shows Accessibility no such window.
    Missing,
    Trouble(Trouble),
}

impl From<Trouble> for Unmatched {
    fn from(trouble: Trouble) -> Unmatched {
        Unmatched::Trouble(trouble)
    }
}

/// Which window of its app is the one to type in, seen from one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Window,
    /// A sheet on it or a dialog keeps the user from working in it.
    Dialog,
    OtherWindow,
}

/// Where typed keys go now, seen from one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeysGo {
    ToWindow,
    /// A menu of its app is open and has them.
    ToMenu,
    ToOtherWindow,
    ToOtherApp,
}

/// An app's window, for the thread that found it.
pub struct Access {
    app: Element,
    window: Element,
}

/// No window has more parts to look at for a sheet than this.
const MOST_PARTS: usize = 200;

impl Access {
    /// Finds the window by its number where macOS tells it, else as the only
    /// one of its app with this title in this place.
    pub fn find(identity: &Identity, looks: impl FnOnce() -> Option<(String, Rect)>) -> Result<Access, Unmatched> {
        let app = Element::app(identity.pid).ok_or(Unmatched::Missing)?;
        let windows = app.elements("AXWindows")?;
        let index = if ax::knows_window_numbers() {
            let is_it = |window: &Element| absent_is_no(window.window_number().map(|number| number == identity.window));
            only(windows.iter().map(is_it).collect::<Result<Vec<bool>, Trouble>>()?.into_iter())?
        } else {
            let (title, bounds) = looks().ok_or(Unmatched::Missing)?;
            only(windows.iter().map(|window| {
                window.frame().is_ok_and(|frame| frame.is_about(bounds))
                    && window.text("AXTitle").is_ok_and(|text| text == title)
            }))?
        };
        let window = windows[index].clone();
        Ok(Access { app, window })
    }

    /// Which window the app would give typed keys to, if it gets any: see
    /// `keyboard`. `sheet_possible` is false when nothing of the same app is in
    /// front of the window, which saves looking for a sheet.
    pub fn focus(&self, sheet_possible: bool) -> Result<Focus, Trouble> {
        if sheet_possible && self.has_sheet()? {
            return Ok(Focus::Dialog);
        }
        match self.app.element("AXFocusedWindow") {
            Ok(focused) if focused == self.window => Ok(Focus::Window),
            Ok(other) if absent_is_no(other.flag("AXModal"))? => Ok(Focus::Dialog),
            Ok(_) | Err(Trouble::Nothing) => Ok(Focus::OtherWindow),
            Err(trouble) => Err(trouble),
        }
    }

    fn has_sheet(&self) -> Result<bool, Trouble> {
        for part in self.window.elements("AXChildren")?.iter().take(MOST_PARTS) {
            if absent_is_no(part.text("AXRole").map(|role| role == "AXSheet"))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Where keys go, as `focused` says (see `focused_element`), which is of this
    /// window's app. Where it does not say which window it is in, the app's
    /// window with the focus counts.
    pub fn keys_go(&self, focused: &Element) -> Result<KeysGo, Trouble> {
        // What has just lost the focus may be gone by now.
        let role = match focused.text("AXRole") {
            Ok(role) => role,
            Err(Trouble::Nothing) => String::new(),
            Err(Trouble::Gone) => return Ok(KeysGo::ToOtherWindow),
            Err(trouble) => return Err(trouble),
        };
        if role.starts_with("AXMenu") {
            return Ok(KeysGo::ToMenu);
        }
        let window = if role == "AXWindow" { Ok(focused.clone()) } else { focused.element("AXWindow") };
        match window {
            Ok(window) if window == self.window => Ok(KeysGo::ToWindow),
            Ok(_) | Err(Trouble::Gone) => Ok(KeysGo::ToOtherWindow),
            Err(Trouble::Nothing) => self.keys_go_by_window(),
            Err(trouble) => Err(trouble),
        }
    }

    /// Where keys go if this window's app has them: to its window with the focus.
    pub fn keys_go_by_window(&self) -> Result<KeysGo, Trouble> {
        match self.app.element("AXFocusedWindow") {
            Ok(focused) if focused == self.window => Ok(KeysGo::ToWindow),
            Ok(_) | Err(Trouble::Nothing) => Ok(KeysGo::ToOtherWindow),
            Err(trouble) => Err(trouble),
        }
    }

    /// Asks for the window to come to the front and to get the keyboard. That
    /// this happened has to be looked at: macOS may refuse or take its time.
    pub fn raise(&self) -> Result<(), Trouble> {
        // Not every window can be the main one.
        let _ = self.window.set_flag("AXMain", true);
        // Nor does every app raise its windows when asked: System Settings says
        // that it cannot. As the main one the window still comes forward with
        // its app.
        match self.window.perform("AXRaise") {
            Ok(()) | Err(Trouble::Nothing) => {}
            Err(trouble) => return Err(trouble),
        }
        self.app.set_flag("AXFrontmost", true)
    }

    /// What the app says about full screen, to compare with `eligible`.
    pub fn is_full_screen(&self) -> Result<bool, Trouble> {
        self.window.flag("AXFullScreen")
    }

    /// The menus of the window's app.
    pub fn menus(&self) -> Result<Vec<MenuItem>, Trouble> {
        menus::read(&self.app)
    }

    /// Chooses an item in them, see `menus::press`.
    pub fn press_menu(&self, path: &[u16], title: &str) -> Result<bool, Trouble> {
        menus::press(&self.app, path, title)
    }

    /// Whether the window is not on screen because it is minimised.
    pub fn is_minimised(&self) -> Result<bool, Trouble> {
        self.window.flag("AXMinimized")
    }

    /// Asks for a size in points, title bar included, and says which one the
    /// window has then: apps have limits of their own and may refuse.
    pub fn resize(&self, to: Size) -> Result<Size, Trouble> {
        match self.window.set_size(to) {
            Ok(()) | Err(Trouble::Nothing) => self.window.size(),
            Err(trouble) => Err(trouble),
        }
    }
}

/// A part that is gone or says nothing about it is no reason to worry; an app
/// that does not answer is.
fn absent_is_no(answer: Result<bool, Trouble>) -> Result<bool, Trouble> {
    match answer {
        Err(Trouble::Nothing | Trouble::Gone) => Ok(false),
        answer => answer,
    }
}

/// Whether the user has hidden the app with all its windows.
pub fn is_hidden(pid: i32) -> Result<bool, Trouble> {
    Element::app(pid).ok_or(Trouble::Nothing)?.flag("AXHidden")
}

/// The process that typed keys go to now. Not the same as the active app, which
/// stays that while one types into Spotlight.
pub fn keyboard() -> Result<Option<i32>, Trouble> {
    let Some(system) = Element::system() else { return Ok(None) };
    match system.element("AXFocusedApplication") {
        Ok(app) => Ok(app.pid()),
        Err(Trouble::Nothing | Trouble::Gone) => Ok(None),
        Err(trouble) => Err(trouble),
    }
}

/// What has the keyboard's focus now: an element of the app that keys go to,
/// and of an open menu while there is one. Asked of the system, and answered
/// by that app, in one question.
pub fn focused_element() -> Result<Option<Element>, Trouble> {
    let Some(system) = Element::system() else { return Ok(None) };
    match system.element("AXFocusedUIElement") {
        Ok(element) => Ok(Some(element)),
        Err(Trouble::Nothing | Trouble::Gone) => Ok(None),
        Err(trouble) => Err(trouble),
    }
}

/// Whether `popup`, a window on the level of menus, is a menu and not a list of
/// completions or the like, which apps put there too and which leaves the keys
/// to the window.
pub fn is_menu(popup: &Shown) -> Result<bool, Trouble> {
    let middle = popup.bounds.at(0.5, 0.5);
    let (app, at) = Element::app(popup.pid).zip(middle).ok_or(Trouble::Nothing)?;
    Ok(app.at(at)?.text("AXRole")?.starts_with("AXMenu"))
}

/// The index of the one that matches.
fn only(matches: impl Iterator<Item = bool>) -> Result<usize, Unmatched> {
    let mut matching = matches.enumerate().filter(|(_, matches)| *matches).map(|(index, _)| index);
    match (matching.next(), matching.next()) {
        (Some(index), None) => Ok(index),
        (Some(_), Some(_)) => Err(Unmatched::Ambiguous),
        (None, _) => Err(Unmatched::Missing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_not_taken_for_a_no() {
        assert_eq!(absent_is_no(Ok(true)), Ok(true));
        assert_eq!(absent_is_no(Err(Trouble::Nothing)), Ok(false));
        assert_eq!(absent_is_no(Err(Trouble::Gone)), Ok(false));
        assert_eq!(absent_is_no(Err(Trouble::NoAnswer)), Err(Trouble::NoAnswer));
        assert_eq!(absent_is_no(Err(Trouble::NoAccess)), Err(Trouble::NoAccess));
    }

    #[test]
    fn only_a_single_match_counts() {
        assert_eq!(only([false, true, false].into_iter()), Ok(1));
        assert_eq!(only([true, false, true].into_iter()), Err(Unmatched::Ambiguous));
        assert_eq!(only([false, false].into_iter()), Err(Unmatched::Missing));
        assert_eq!(only([].into_iter()), Err(Unmatched::Missing));
    }
}
