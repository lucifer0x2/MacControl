//! The windows that can be opened from the other Mac.

use super::eligible::{self, is_ordinary, may_be_offered, shortened, title};
use super::geometry::Size;
use super::handle::Identity;
use super::process::{self, App, Started};
use super::server::{self, Displays, Shown};
use std::collections::HashMap;
use std::fmt;

/// Longer lists are cut: the windows furthest back are left out.
pub const MOST_WINDOWS: usize = 200;

/// A window to offer.
#[derive(Clone, PartialEq)]
pub struct Listed {
    pub identity: Identity,
    pub app: String,
    pub title: String,
    /// In points.
    pub size: Size,
}

/// Without the names, so that they do not get into a log by accident.
impl fmt::Debug for Listed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("Listed").field("identity", &self.identity).field("size", &self.size).finish_non_exhaustive()
    }
}

/// The app behind a process, with its start; `None` if it is not to be offered.
type Owner = Option<(Started, App)>;

/// The windows that can be opened right now, front to back. Empty without the
/// Screen Recording grant, as no window has a title then. Not for a locked
/// screen: what lies behind the lock is nobody's to list.
pub fn windows() -> Vec<Listed> {
    windows_of(|_| true)
}

/// Whether a window is in full screen now, in which case it is not offered.
pub fn is_full_screen(window: &Identity) -> bool {
    let shown = server::down_to(window.window).pop().filter(|shown| shown.id == window.window);
    shown.is_some_and(|shown| eligible::is_full_screen(&shown, &server::displays()))
}

/// The title of one window, cut as in the list. Whose window it is the caller
/// has checked just before.
pub fn title_of(window: &Identity) -> Option<String> {
    title(&server::looks(window.window)?.0)
}

/// `windows`, but only of the processes that `wanted` picks. Nothing is read of
/// the others' names.
pub fn windows_of(wanted: impl Fn(i32) -> bool) -> Vec<Listed> {
    let owner = |pid| Some(pid).filter(|pid| wanted(*pid)).and_then(owner);
    choose(&server::displays(), |wanted| server::on_screen_named(wanted), owner)
}

fn owner(pid: i32) -> Owner {
    let app = process::app(pid).filter(may_be_offered)?;
    Some((process::started(pid)?, app))
}

/// `read` gives the windows on screen that a test picks, with the names of the
/// app and the window. Windows that are not offered are not asked for.
fn choose<R>(displays: &Displays, read: R, owner: impl Fn(i32) -> Owner) -> Vec<Listed>
where
    R: FnOnce(&dyn Fn(&Shown) -> bool) -> Vec<(Shown, String, String)>,
{
    let owners = std::cell::RefCell::new(HashMap::<i32, Owner>::new());
    let owner_of = |pid: i32| owners.borrow_mut().entry(pid).or_insert_with(|| owner(pid)).clone();
    let wanted = |window: &Shown| is_ordinary(window, displays) && owner_of(window.pid).is_some();
    let offered = read(&wanted).into_iter().filter_map(|(window, app_name, window_title)| {
        let (started, app) = owner_of(window.pid)?;
        let name = if app.name.is_empty() { &app_name } else { &app.name };
        Some(Listed {
            identity: Identity { window: window.id, pid: window.pid, started },
            app: shortened(name),
            title: title(&window_title)?,
            size: window.bounds.size(),
        })
    });
    offered.take(MOST_WINDOWS).collect()
}

#[cfg(test)]
mod tests {
    use super::super::geometry::Rect;
    use super::*;

    const EDITOR: i32 = 10;
    const VAULT: i32 = 20;
    const ENDED: i32 = 30;

    fn displays() -> Displays {
        Displays { main: Rect::new(0.0, 0.0, 1500.0, 900.0), housing: 0.0, others: vec![] }
    }

    fn window(id: u32, pid: i32) -> Shown {
        Shown { id, pid, layer: 0, bounds: Rect::new(10.0, 10.0, 640.0, 480.0), alpha: 1.0 }
    }

    fn owner(pid: i32) -> Owner {
        let name = if pid == EDITOR { "Editor" } else { "" };
        (pid != VAULT && pid != ENDED)
            .then(|| (Started::at(pid as u64), App { name: name.into(), bundle_id: None, regular: true }))
    }

    fn list(windows: Vec<(Shown, &str)>) -> Vec<Listed> {
        let read = |wanted: &dyn Fn(&Shown) -> bool| {
            let wanted = windows.iter().filter(|(window, _)| wanted(window));
            wanted.map(|(window, title)| (*window, "Owner".to_string(), title.to_string())).collect()
        };
        choose(&displays(), read, owner)
    }

    #[test]
    fn windows_keep_their_order_and_get_the_name_of_their_app() {
        let listed = list(vec![(window(3, EDITOR), "Letter"), (window(1, EDITOR), "Draft"), (window(2, 40), "Other")]);
        let names: Vec<_> = listed.iter().map(|w| (w.identity.window, w.app.as_str(), w.title.as_str())).collect();
        assert_eq!(names, [(3, "Editor", "Letter"), (1, "Editor", "Draft"), (2, "Owner", "Other")]);
        assert_eq!(listed[0].size, Size { width: 640.0, height: 480.0 });
        assert_eq!(listed[0].identity.started, Started::at(10));
    }

    #[test]
    fn two_windows_alike_are_both_listed() {
        let listed = list(vec![(window(1, EDITOR), "Same"), (window(2, EDITOR), "Same")]);
        assert_eq!(listed.len(), 2);
        assert_ne!(listed[0].identity, listed[1].identity);
    }

    #[test]
    fn what_is_not_offered_is_left_out() {
        let panel = Shown { layer: 25, ..window(4, EDITOR) };
        let listed = list(vec![
            (window(1, VAULT), "All passwords"),
            (window(2, ENDED), "Of an app that ended meanwhile"),
            (window(3, EDITOR), "  "),
            (panel, "A panel"),
            (window(5, EDITOR), "Letter"),
        ]);
        assert_eq!(listed.iter().map(|w| w.identity.window).collect::<Vec<_>>(), [5]);
    }

    #[test]
    fn a_long_list_is_cut_at_the_back_after_leaving_windows_out() {
        let windows = (0..300).map(|id| (window(id, if id < 50 { VAULT } else { EDITOR }), "A window")).collect();
        let listed = list(windows);
        assert_eq!(listed.len(), MOST_WINDOWS);
        assert_eq!((listed[0].identity.window, listed[199].identity.window), (50, 249));
    }

    #[test]
    fn names_do_not_get_into_a_log() {
        let shown = format!("{:?}", list(vec![(window(3, EDITOR), "Letter")]));
        assert!(shown.contains("window: 3") && !shown.contains("Letter") && !shown.contains("Editor"), "{shown}");
    }
}
