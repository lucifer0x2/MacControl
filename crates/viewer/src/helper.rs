//! The viewer's end of a remote window on this Mac. The window is a program of
//! its own (see `window`), which gets what there is to show over a socket and
//! sends back what the user does in it. It ends when the socket does, and the
//! viewer hears at once when the program has ended, for whatever reason.

mod all;
mod door;
mod line;
mod outgoing;
mod questions;
mod sink;
mod wire;

pub use all::close_all;
pub(crate) use door::Invitation;
pub(crate) use outgoing::Outgoing;
pub use sink::WindowSink;
pub(crate) use wire::{FromWindow, Label, ToWindow, Wire};

use crate::launch::Helper;
use line::{Line, Patience};
use macremote_proto::{AppIcon, MenuItem, MenuOutcome, Name, Size, StopReason, ViewKey, WindowInput, WindowState};
use std::sync::Arc;

/// What a window is called when it opens.
#[derive(Clone)]
pub struct Who {
    pub title: Name,
    pub app: Name,
    /// The other Mac, as the user knows it.
    pub host: String,
}

/// Why a window shows no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    Stopped(StopReason),
    Paused,
    ConnectionLost,
}

/// What a window has to say. It comes in order, on one thread of the window's
/// own, which must not be held up.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// It is on screen.
    Opened,
    /// Aimed at this view in this generation.
    Input(ViewKey, WindowInput),
    /// The user has resized the window; the host is asked to do the same.
    Resize { key: ViewKey, request: u32, points: Size },
    /// The window wants the menus of the host's app.
    ListMenus { key: ViewKey, request: u32 },
    /// The user chose an item of them.
    PressMenu { key: ViewKey, request: u32, path: Vec<u16>, title: Name },
    /// The picture can be this many pixels large.
    Covers { width: u16, height: u16 },
    /// The user works in this window, or no longer does. By then it has let go
    /// of every key and button.
    Focus(bool),
    /// The last event, and it always comes.
    Closed(Ending),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// With `LocalWindow::close`, or by dropping it.
    Asked,
    ByUser,
    /// The program ended by itself: it crashed or was killed.
    Died,
    /// It did not answer any more and was ended.
    Stuck,
    NotStarted(String),
}

/// A window of another Mac on this one. No method waits for the window, and
/// none has an effect once it is closed. Dropping this closes it.
pub struct LocalWindow(Arc<Line>);

/// Opens a window with the program that came with this one. Returns at once:
/// what the window is told before it is there waits for it. The frames for it
/// go into the sink, which belongs to a thread that serves only this window.
pub fn open(who: Who, on_event: impl Fn(Event) + Send + Sync + 'static) -> (LocalWindow, WindowSink) {
    open_with(Helper::find(), who, on_event)
}

/// The same with another program, for tests.
pub fn open_with(
    program: Option<Helper>,
    who: Who,
    on_event: impl Fn(Event) + Send + Sync + 'static,
) -> (LocalWindow, WindowSink) {
    open_patiently(Patience::USUAL, program, who, on_event)
}

fn open_patiently(
    patience: Patience,
    program: Option<Helper>,
    who: Who,
    on_event: impl Fn(Event) + Send + Sync + 'static,
) -> (LocalWindow, WindowSink) {
    let (line, called_off) = Line::new(patience);
    let Who { title, app, host } = who;
    line.say(ToWindow::Who { title, app, host: Name::new(&host) });
    all::add(&line);
    let window = line.clone();
    std::thread::Builder::new()
        .name("window".into())
        .spawn(move || {
            let ending = window.serve(program, &called_off, &on_event);
            window.hang_up(ending.clone());
            on_event(Event::Closed(ending));
            window.see_out();
        })
        .expect("spawn window thread");
    (LocalWindow(line.clone()), WindowSink::new(line))
}

impl LocalWindow {
    pub fn set_title(&self, title: Name) {
        self.0.say(ToWindow::Title(title));
    }

    pub fn set_icon(&self, icon: AppIcon) {
        self.0.say(ToWindow::Icon(icon));
    }

    pub fn set_menus(&self, key: ViewKey, request: u32, menus: Vec<MenuItem>) {
        self.0.say(ToWindow::Menus(key, request, menus));
    }

    pub fn menu_pressed(&self, key: ViewKey, request: u32, outcome: MenuOutcome) {
        self.0.say(ToWindow::MenuPressed(key, request, outcome));
    }

    /// Pictures of this view are about to come: call it before asking the host
    /// to start it. Takes a cover away; older generations are refused from here on.
    pub fn await_picture(&self, key: ViewKey) {
        self.0.say(ToWindow::Await(key));
    }

    /// What the host says of its window, every time it does.
    pub fn set_state(&self, key: ViewKey, state: WindowState) {
        self.0.say(ToWindow::State(key, state));
    }

    /// Takes the picture away at once and says why. There is none again before
    /// `await_picture`.
    pub fn cover(&self, why: Cover) {
        self.0.say(ToWindow::Cover(why));
    }

    pub fn close(&self) {
        self.0.hang_up(Ending::Asked);
    }
}

impl Drop for LocalWindow {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests;
