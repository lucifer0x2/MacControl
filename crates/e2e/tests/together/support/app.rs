//! Stands for the viewer's app: notes what the link tells it.

use super::log::Log;
use macremote_viewer::net::{Desktop, Link, Ui, WindowEnd};
use std::sync::Weak;

/// What the link has told the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Connected(bool),
    Failed(String),
    ViewsMissing,
    WindowEnded(WindowEnd),
    /// How Desktop stood when something about the views had changed.
    Desktop(Desktop),
}

pub struct App {
    pub told: Log<Told>,
    pub status: Log<String>,
    pub link: Weak<Link>,
}

impl Ui for App {
    fn hello(&self, _width: u32, _height: u32) {}
    fn status(&self, text: String) {
        self.status.note(text);
    }
    fn connected(&self, connected: bool) {
        self.told.note(Told::Connected(connected));
    }
    fn failed(&self, error: String) {
        self.told.note(Told::Failed(error));
    }
    fn sign_in(&self, _url: &str) {}
    fn views_missing(&self) {
        self.told.note(Told::ViewsMissing);
    }
    fn views(&self) {
        if let Some(link) = self.link.upgrade() {
            self.told.note(Told::Desktop(link.desktop()));
        }
    }
    fn window_ended(&self, why: WindowEnd) {
        self.told.note(Told::WindowEnded(why));
    }
}
