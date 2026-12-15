//! Opening a window the user picked: on this Mac a program of its own (see
//! `helper`), on the other a view of the connection (see `net`), and between
//! them what each has to tell the other.

use crate::helper::{self, Cover, Ending, Event, LocalWindow, Who};
use crate::launch::Helper;
use crate::net::{Link, NotOpened, OpenWindow, RemoteWindow, Suspension, WindowNews};
use macremote_proto::{StopReason, WindowInfo};
use std::sync::{Arc, Mutex};

/// A window of the host that the user wants on this Mac.
#[derive(Clone)]
pub struct Picked {
    pub window: WindowInfo,
    /// The other Mac, as the user knows it.
    pub host: String,
}

/// Puts remote windows on this Mac's screen.
pub trait WindowOpener {
    /// Returns at once. `problem` hears, on any thread, why the window on this
    /// Mac failed if it did; why the other Mac ended it goes to `net::Ui`.
    fn open(&self, link: &Arc<Link>, picked: Picked, problem: Problem) -> Result<(), NotOpened>;
}

pub type Problem = Box<dyn Fn(&'static str) + Send + Sync>;

/// With the program that came with this one.
pub struct LocalWindows {
    program: Option<Helper>,
}

impl LocalWindows {
    pub fn new() -> LocalWindows {
        LocalWindows { program: Helper::find() }
    }

    /// With another program, for tests.
    pub fn of(program: Helper) -> LocalWindows {
        LocalWindows { program: Some(program) }
    }
}

impl Default for LocalWindows {
    fn default() -> LocalWindows {
        LocalWindows::new()
    }
}

impl WindowOpener for LocalWindows {
    fn open(&self, link: &Arc<Link>, picked: Picked, problem: Problem) -> Result<(), NotOpened> {
        let Picked { window, host } = picked;
        let remote: Arc<Mutex<Option<RemoteWindow>>> = Arc::default();
        // Until it is there the local window's events wait, on their thread.
        let mut opening = remote.lock().unwrap();
        let who = Who { title: window.title, app: window.app, host };
        let events = remote.clone();
        let (local, sink) = helper::open_with(self.program.clone(), who, move |event| {
            let remote = events.lock().unwrap().clone();
            if let Some(remote) = remote {
                on_event(&remote, event, &problem);
            }
        });
        // `local` goes with this, and that closes the window.
        let news = Box::new(move |news| on_news(&local, news));
        let opened = link.open_window(OpenWindow { handle: window.handle, sink: Box::new(sink), news })?;
        *opening = Some(opened);
        Ok(())
    }
}

/// What the local window says, for the host.
fn on_event(remote: &RemoteWindow, event: Event, problem: &Problem) {
    match event {
        Event::Opened => {}
        Event::Input(key, input) => remote.input(key, input),
        Event::Resize { key, request, points } => remote.resize(key, request, points),
        Event::ListMenus { key, request } => remote.list_menus(key, request),
        Event::PressMenu { key, request, path, title } => remote.press_menu(key, request, path, title),
        Event::Covers { width, height } => remote.set_covered(width, height),
        Event::Focus(focused) => remote.set_focused(focused),
        Event::Closed(ending) => {
            remote.close();
            if let Some(why) = why_failed(&ending) {
                eprintln!("a window on this Mac failed: {ending:?}");
                problem(why);
            }
        }
    }
}

fn why_failed(ending: &Ending) -> Option<&'static str> {
    match ending {
        Ending::Asked | Ending::ByUser => None,
        Ending::NotStarted(_) => Some("The window could not be opened on this Mac."),
        Ending::Died | Ending::Stuck => Some("The window on this Mac stopped working and was closed."),
    }
}

/// What the link says, for the local window. None of this waits.
fn on_news(local: &LocalWindow, news: WindowNews) {
    match news {
        WindowNews::Starting(key) => local.await_picture(key),
        WindowNews::Started(..) => {}
        WindowNews::State(key, state) => local.set_state(key, state),
        WindowNews::Icon(icon) => local.set_icon(icon),
        WindowNews::Title(title) => local.set_title(title),
        WindowNews::Menus(key, request, menus) => local.set_menus(key, request, menus),
        WindowNews::MenuPressed(key, request, outcome) => local.menu_pressed(key, request, outcome),
        WindowNews::Suspended(why) => local.cover(cover(why)),
        WindowNews::Ended(_) => local.close(),
    }
}

fn cover(why: Suspension) -> Cover {
    match why {
        Suspension::Locked => Cover::Stopped(StopReason::Locked),
        Suspension::Paused => Cover::Paused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_says_why_there_is_no_picture() {
        assert_eq!(cover(Suspension::Locked), Cover::Stopped(StopReason::Locked));
        assert_eq!(cover(Suspension::Paused), Cover::Paused);
    }

    #[test]
    fn only_what_the_user_did_not_do_is_a_problem() {
        assert_eq!(why_failed(&Ending::ByUser), None);
        assert_eq!(why_failed(&Ending::Asked), None);
        for ending in [Ending::Died, Ending::Stuck, Ending::NotStarted("no such file".into())] {
            assert!(why_failed(&ending).is_some());
        }
    }
}
