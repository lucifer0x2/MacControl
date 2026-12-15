//! The menus of the window's app: read for the viewer, and an item chosen as the
//! user would choose it. What an item does, the app does to the window it types
//! into, so that has to be this one first, as for a key; it is brought to the
//! front for it, as for a click. Titles are never logged.

use super::{OneWindow, AT_MOST};
use crate::input::fingers::Post;
use crate::session::hands::Report;
use crate::window::{aim, Desktop, Refusal};
use macremote_proto::{Control, MenuOutcome, ViewOnly};
use std::time::Duration;

/// Reading all the menus of an app takes many questions.
const READING_AT_MOST: Duration = Duration::from_millis(1500);

impl<D: Desktop, P: Post> OneWindow<D, P> {
    pub(super) fn read_menus(&mut self, request: u32) {
        self.desktop.allow(&self.wanted, READING_AT_MOST);
        let menus = self.desktop.menus(&self.window).unwrap_or_default();
        (self.reports)(Report::Menus { request, menus });
    }

    pub(super) fn choose_menu(&mut self, request: u32, path: &[u16], title: &str) {
        self.desktop.allow(&self.wanted, AT_MOST);
        let outcome = self.chosen(path, title);
        if outcome != MenuOutcome::Done {
            crate::log::info(&format!("menu item for a window not chosen: {outcome:?}"));
        }
        (self.reports)(Report::MenuPressed { request, outcome });
    }

    fn chosen(&mut self, path: &[u16], title: &str) -> MenuOutcome {
        // The user chose it in a window that had the focus, which went
        // elsewhere since.
        if !self.focused {
            return MenuOutcome::Refused(ViewOnly::Behind);
        }
        if let Err(refusal) = aim::bring_forward(&self.window, &self.desktop) {
            return refused(refusal);
        }
        match self.desktop.press_menu(&self.window, path, title) {
            Ok(true) => MenuOutcome::Done,
            Ok(false) => MenuOutcome::Changed,
            Err(unmatched) => refused(Refusal::from(unmatched)),
        }
    }
}

fn refused(refusal: Refusal) -> MenuOutcome {
    match refusal.control() {
        Some(Control::ViewOnly(why)) => MenuOutcome::Refused(why),
        // The screen is locked, or nobody waits for this any more.
        _ => MenuOutcome::Refused(ViewOnly::NotOnScreen),
    }
}
