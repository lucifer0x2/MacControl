//! What the picker lists, finds and says. The list comes from the link, the
//! search and the selection from the user.

use super::super::situation::Situation;
use crate::clean::{clean, isolated};
use crate::net::{Listing, NotOpened, Session, WindowEnd, WindowList, MAX_OPEN_WINDOWS};
use macremote_proto::{StopReason, WindowHandle, WindowInfo};
use objc2_foundation::{NSString, NSStringCompareOptions};

#[derive(Default)]
pub(in crate::app) struct Model {
    list: WindowList,
    query: String,
    /// What is listed after the search, in order.
    rows: Vec<WindowInfo>,
    selected: Option<WindowHandle>,
    open_windows: usize,
    connected: bool,
    /// What became of the last thing the user wanted.
    said: Option<Remark>,
}

/// What the user has to know besides the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Remark {
    Info(&'static str),
    Problem(&'static str),
}

impl Model {
    /// Takes in how the session stands. Says whether the host has to be asked
    /// for its windows.
    pub fn update(&mut self, situation: &Situation, list: WindowList, open_windows: usize) -> bool {
        self.connected = situation.connected && situation.session == Session::Views;
        self.open_windows = open_windows;
        let ask = self.connected && list.listing == Listing::Unknown && !list.loading;
        self.list = list;
        self.sort_out();
        ask
    }

    pub fn search(&mut self, query: &str) {
        self.query = query.to_string();
        self.sort_out();
    }

    pub fn rows(&self) -> &[WindowInfo] {
        &self.rows
    }

    pub fn select(&mut self, row: Option<usize>) {
        self.selected = row.and_then(|row| self.rows.get(row)).map(|window| window.handle);
    }

    pub fn selected_row(&self) -> Option<usize> {
        self.rows.iter().position(|window| Some(window.handle) == self.selected)
    }

    /// The window to open, if one can be now.
    pub fn picked(&self) -> Option<&WindowInfo> {
        self.rows.get(self.selected_row()?).filter(|_| self.connected && self.open_windows < MAX_OPEN_WINDOWS)
    }

    pub fn say(&mut self, remark: Option<Remark>) {
        self.said = remark;
    }

    /// Takes the place of an empty list.
    pub fn placeholder(&self) -> Option<String> {
        if !self.connected {
            return Some("Connecting…".into());
        }
        let text = match &self.list.listing {
            Listing::Unknown => "Looking for windows…",
            Listing::Locked => "The other Mac is locked.",
            Listing::NoAnswer if self.list.loading => "Looking for windows…",
            Listing::NoAnswer => "The other Mac did not answer. Refresh to ask again.",
            Listing::Windows(windows) if windows.is_empty() => {
                "No windows. Listed are those with a title on the main display and in the Space in front, \
                 and only if the other Mac may record its screen."
            }
            Listing::Windows(_) if self.rows.is_empty() => {
                return Some(format!("No window matches “{}”.", isolated(&self.query)))
            }
            Listing::Windows(_) => return None,
        };
        Some(text.into())
    }

    pub fn remark(&self) -> Option<Remark> {
        self.said.or((self.open_windows >= MAX_OPEN_WINDOWS).then_some(Remark::Info(TOO_MANY)))
    }

    /// Lists what the search leaves. The first is selected unless the user's
    /// choice is still there, so that Return opens what was found.
    fn sort_out(&mut self) {
        let words: Vec<String> = self.query.split_whitespace().map(folded).collect();
        let windows = match &self.list.listing {
            Listing::Windows(windows) => windows.as_slice(),
            _ => &[],
        };
        let matches = |window: &&WindowInfo| {
            let text = folded(&format!("{} {}", window.app.as_str(), window.title.as_str()));
            words.iter().all(|word| text.contains(word))
        };
        self.rows = windows.iter().filter(matches).cloned().collect();
        self.rows.sort_by_cached_key(|window| (folded(window.app.as_str()), folded(window.title.as_str())));
        if self.selected_row().is_none() {
            self.selected = self.rows.first().map(|window| window.handle);
        }
    }
}

const TOO_MANY: &str = "A remote window is open. Close it to open another one.";

/// For comparing: as it is shown, but without case, accents and width. The
/// Vietnamese d with a stroke is a letter of its own to macOS, but not to
/// somebody who types fast.
fn folded(text: &str) -> String {
    let options = NSStringCompareOptions::CaseInsensitiveSearch
        | NSStringCompareOptions::DiacriticInsensitiveSearch
        | NSStringCompareOptions::WidthInsensitiveSearch;
    let folded = NSString::from_str(&clean(text)).stringByFoldingWithOptions_locale(options, None);
    folded.to_string().replace(['đ', 'Đ'], "d")
}

/// Why a window is gone from this Mac, unless the user knows. That it was
/// closed on the other one is mostly their own doing, with Command-W.
pub(in crate::app) fn why_ended(end: WindowEnd) -> Option<Remark> {
    Some(Remark::Problem(match end {
        WindowEnd::Closed => return None,
        WindowEnd::Stopped(StopReason::SourceClosed) => {
            return Some(Remark::Info("The window was closed on the other Mac."));
        }
        WindowEnd::Disconnected => "The connection was lost, and the remote window ended with it.",
        WindowEnd::Stopped(StopReason::NotAvailable) => "The other Mac does not have that window any more.",
        WindowEnd::Stopped(StopReason::NoPermission) => {
            "The other Mac is not allowed to record its screen. Allow MacRemote Host there, in System Settings > \
             Privacy & Security."
        }
        WindowEnd::Stopped(StopReason::EncoderFailed) => "The other Mac could not encode one more picture.",
        WindowEnd::Stopped(_) => "The other Mac could not go on showing the window.",
    }))
}

pub(in crate::app) fn why_not_opened(why: NotOpened) -> &'static str {
    match why {
        NotOpened::NotConnected => "There is no connection that could show the window.",
        NotOpened::Locked => "The other Mac is locked.",
        NotOpened::TooMany => TOO_MANY,
    }
}

#[cfg(test)]
mod tests;
