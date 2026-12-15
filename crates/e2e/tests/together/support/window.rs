//! A remote window as a local one would have it: it hears the news, knows which
//! picture is on screen, and sends input aimed at that.

use super::log::Log;
use super::screen::Screen;
use macremote_proto::{Control, Size, ViewKey, WindowEvent, WindowInput, WindowState};
use macremote_viewer::net::{RemoteWindow, Suspension, WindowEnd, WindowNews};

pub struct Window {
    /// The window of the host's Mac.
    pub source: u32,
    pub remote: RemoteWindow,
    pub screen: Screen,
    pub news: Log<WindowNews>,
}

impl Window {
    /// The newest generation that was asked for.
    pub fn key(&self) -> ViewKey {
        self.news.with(newest_key).expect("it starts at once")
    }

    /// The newest that the host has said about it in this generation.
    pub fn state(&self) -> Option<WindowState> {
        let key = self.key();
        let of_it = |news: &WindowNews| state_of(news).filter(|(of, _)| *of == key).map(|(_, state)| state);
        self.news.with(|news| news.iter().rev().find_map(of_it))
    }

    /// Waits until the window takes input and has a picture of the newest
    /// generation.
    pub fn ready(&self) -> ViewKey {
        let key = self.news.wait("a window that takes input", |news| {
            let key = newest_key(news)?;
            let allowed = |(of, state): (ViewKey, WindowState)| of == key && state.control == Control::Allowed;
            news.iter().filter_map(state_of).any(allowed).then_some(key)
        });
        self.screen.seen.wait("its picture", |seen| {
            let of_it = |seen: &super::screen::Seen| matches!(seen, super::screen::Seen::Picture(picture) if picture.key == Some(key));
            seen.iter().any(of_it).then_some(())
        });
        key
    }

    /// Waits for what `pick` finds in the news after the first `before`.
    pub fn hears<T>(&self, what: &str, before: usize, mut pick: impl FnMut(&WindowNews) -> Option<T>) -> T {
        self.news.wait(what, |news| news[before..].iter().find_map(&mut pick))
    }

    pub fn suspended(&self, before: usize) -> Suspension {
        let pick = |news: &WindowNews| if let WindowNews::Suspended(why) = news { Some(*why) } else { None };
        self.hears("a suspension", before, pick)
    }

    pub fn ended(&self) -> WindowEnd {
        self.hears("the end", 0, |news| if let WindowNews::Ended(why) = news { Some(*why) } else { None })
    }

    /// The geometry of the picture on screen, if it is the one the host has
    /// spoken of last. Without that a position in it means nothing, and a local
    /// window sends none.
    pub fn in_step(&self) -> Option<u32> {
        let (key, state) = (self.key(), self.state()?);
        let shown = self.screen.latest()?;
        (shown.key == Some(key) && shown.number >= state.first_frame).then_some(state.geometry)
    }

    /// As the local window does with a key or a position.
    pub fn send(&self, event: WindowEvent) -> Option<WindowInput> {
        let positioned = !matches!(event, WindowEvent::Key { .. });
        let geometry = match self.in_step() {
            Some(geometry) => geometry,
            None if positioned => return None,
            None => self.state()?.geometry,
        };
        // What the window does not take now, the local window keeps back.
        let control = self.state()?.control;
        let taken = match event {
            WindowEvent::Key { code, flags, down: true } => control.takes_key(code, flags),
            WindowEvent::Key { .. } => true,
            WindowEvent::Pointer { .. } | WindowEvent::Scroll { .. } => control.takes_pointer(),
        };
        if !taken {
            return None;
        }
        let input = WindowInput { geometry, event };
        self.remote.input(self.key(), input);
        Some(input)
    }

    /// Asks for a size and waits for the answer.
    pub fn resize(&self, request: u32, points: (u32, u32)) -> WindowState {
        let (before, key) = (self.news.len(), self.key());
        self.remote.resize(key, request, Size::new(points.0, points.1).unwrap());
        self.hears("the answer to a resize", before, |news| {
            state_of(news).map(|(_, state)| state).filter(|state| state.resize == Some(request))
        })
    }
}

fn newest_key(news: &[WindowNews]) -> Option<ViewKey> {
    news.iter().rev().find_map(|news| if let WindowNews::Starting(key) = news { Some(*key) } else { None })
}

fn state_of(news: &WindowNews) -> Option<(ViewKey, WindowState)> {
    if let WindowNews::State(key, state) = news {
        Some((*key, *state))
    } else {
        None
    }
}

pub fn key(code: u16, down: bool) -> WindowEvent {
    WindowEvent::Key { code, down, flags: 0 }
}

pub fn pointer(x: f32, y: f32, buttons: u8) -> WindowEvent {
    WindowEvent::Pointer { x, y, buttons, clicks: 1 }
}
