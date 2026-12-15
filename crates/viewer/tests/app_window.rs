//! The app and its main window against a host played by the test. Nothing is shown and no
//! event is sent: the test calls what the controls would. It needs a user who is
//! logged in, so it runs only when asked for:
//!
//! `cargo test -p macremote-viewer --test app_window -- --ignored`
//!
//! With `MACREMOTE_PICTURES` set to a folder it leaves pictures of the window
//! there.

#[path = "app_window/endings.rs"]
mod endings;
#[path = "app_window/faces.rs"]
mod faces;
#[path = "views_over_quic/host.rs"]
#[allow(dead_code, reason = "shared with other tests")]
mod host;

use host::{loopback, sink, By, Host};
use macremote_proto::{Message, Name, Size, StopReason, ViewKey, WindowHandle, WindowInfo};
use macremote_transport::Views;
use macremote_viewer::app::offscreen::{App, Item};
use macremote_viewer::app::{Picked, Problem, Start, WindowOpener};
use macremote_viewer::net::{Link, NotOpened, OpenWindow, RemoteWindow};
use objc2::sel;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const TESTS: [(&str, fn()); 4] = [
    ("hw_the_window_shows_what_there_is_to_use", faces::the_window_shows_what_there_is_to_use),
    ("hw_the_user_hears_why_a_window_is_gone", endings::the_user_hears_why_a_window_is_gone),
    ("hw_a_window_the_user_closed_on_the_host_is_no_problem", endings::a_window_closed_on_the_host_is_no_problem),
    ("hw_desktop_comes_into_view_when_the_user_turns_it_on", endings::desktop_comes_into_view_when_turned_on),
];

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |wanted: &str| arguments.iter().any(|argument| argument == wanted);
    if has("--list") {
        return;
    }
    let filter = arguments.iter().find(|argument| !argument.starts_with('-'));
    // The recent hosts are kept there, and the test's are none of the user's.
    let home = std::env::temp_dir().join(format!("mr-app-window-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    for (name, test) in TESTS {
        if filter.is_some_and(|filter| !name.contains(filter.as_str())) {
            continue;
        }
        if !has("--ignored") && !has("--include-ignored") {
            println!("test {name} ... ignored, needs a user who is logged in");
            continue;
        }
        println!("test {name} ...");
        test();
        println!("test {name} ... ok");
    }
    std::fs::remove_dir_all(&home).unwrap();
}

/// Opens the view of a window, but no window on this Mac.
#[derive(Default, Clone)]
struct Opener {
    opened: Rc<RefCell<Vec<(WindowHandle, String)>>>,
    /// The last one, and the way to say what is wrong with it on this Mac.
    last: Rc<RefCell<Option<(RemoteWindow, Problem)>>>,
}

impl WindowOpener for Opener {
    fn open(&self, link: &Arc<Link>, picked: Picked, problem: Problem) -> Result<(), NotOpened> {
        let (handle, (sink, _)) = (picked.window.handle, sink());
        self.opened.borrow_mut().push((handle, picked.host));
        let remote = link.open_window(OpenWindow { handle, sink, news: Box::new(|_| {}) })?;
        *self.last.borrow_mut() = Some((remote, problem));
        Ok(())
    }
}

fn window(handle: u64, app: &str, title: &str) -> WindowInfo {
    let points = Size::new(800, 600).unwrap();
    WindowInfo { handle: WindowHandle(handle), app: Name::new(app), title: Name::new(title), points }
}

fn keep(name: &str, picture: Option<Vec<u8>>) {
    let picture = picture.expect("the window can be drawn");
    if let Some(folder) = std::env::var_os("MACREMOTE_PICTURES") {
        std::fs::write(PathBuf::from(folder).join(format!("{name}.png")), picture).unwrap();
    }
}

fn lists(app: &App, host: &Host, windows: Vec<WindowInfo>) {
    let Message::ListWindows { request } = app.hears(host) else { panic!("the host is asked for its windows") };
    host.says(Message::Windows { request, locked: false, windows });
}

trait Hears {
    fn hears(&self, host: &Host) -> Message;
    fn starts(&self, host: &Host) -> ViewKey;
    fn keeps(&self, name: &str);
    fn can(&self, title: &str) -> bool;
}

impl Hears for App {
    /// The next message that is about neither a size nor a frame, while the app
    /// goes on.
    fn hears(&self, host: &Host) -> Message {
        let heard = RefCell::new(None);
        self.until("a message", |_| {
            let mut heard = heard.borrow_mut();
            let passed_over = |message: &Message| {
                let Message::View { message, .. } = message else { return false };
                matches!(**message, Message::MaxResolution { .. } | Message::Recover { .. })
            };
            *heard = heard.take().or_else(|| host.hears_now()).filter(|message| !passed_over(message));
            heard.is_some()
        });
        heard.into_inner().unwrap()
    }

    fn starts(&self, host: &Host) -> ViewKey {
        match self.hears(host) {
            Message::StartView(start) => {
                host.says(Message::ViewStarted { key: start.key, pixels: Size::new(1600, 1000).unwrap() });
                start.key
            }
            other => panic!("{other:?} instead of a start"),
        }
    }

    fn keeps(&self, name: &str) {
        self.settle();
        keep(name, self.picture());
    }

    fn can(&self, title: &str) -> bool {
        self.session_menu().iter().any(|item| item.title == title && item.enabled)
    }
}
