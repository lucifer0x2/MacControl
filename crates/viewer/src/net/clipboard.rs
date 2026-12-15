//! The clipboard between this Mac and the host: sent or fetched when the user
//! says so, or kept the same on both by itself once the user switches that on.

use super::outbox::Outbox;
use super::{Link, Session, Standby};
use macremote_clipboard::{Clipboard, Told};
use macremote_proto::{read_message, Message, NoClipboard, CLIPBOARD_SINCE};
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// What the clipboard is read or replaced for. That can wait for the user to
/// answer macOS, and by then another host may be connected, or the user may
/// have changed their mind.
struct Whose {
    host: Weak<Outbox>,
    /// For what happens by itself: the setting it comes from.
    sync: Option<Weak<Syncing>>,
}

impl Whose {
    fn holds(&self) -> bool {
        self.host.upgrade().is_some_and(|host| host.is_open())
            && self.sync.as_ref().is_none_or(|sync| sync.strong_count() > 0)
    }
}

/// Exists from when the user switches automatic sending on until they switch
/// it off.
#[derive(Default)]
struct Syncing;

#[derive(Default)]
pub(super) struct Shared {
    here: OnceLock<Clipboard<Whose>>,
    /// The user's setting. Off at every start; it outlasts a connection.
    sync: Mutex<Option<Arc<Syncing>>>,
    /// `Link::clipboard_rests` when it was looked at last.
    rests: Mutex<bool>,
}

const RESTS: &str = "The other Mac is locked, and its clipboard with it";

impl Link {
    pub(super) fn start_clipboard(self: &Arc<Self>) {
        let link = Arc::downgrade(self);
        let here = Clipboard::start(Whose::holds, move |whose, told| {
            if let Some(link) = link.upgrade() {
                link.on_own_clipboard(whose, told);
            }
        });
        let _ = self.clipboard.here.set(here);
    }

    /// Whether the clipboard can be sent and fetched now.
    pub fn clipboard_usable(&self) -> bool {
        self.clipboard_known() && !self.clipboard_rests()
    }

    /// The host is locked and the user does not see its lock screen: then it
    /// neither gives its clipboard away nor takes ours.
    pub fn clipboard_rests(&self) -> bool {
        self.locked() && self.session() == Session::Views && !self.desktop_runs()
    }

    /// Whether a host is connected that knows about the clipboard, and not
    /// paused.
    fn clipboard_known(&self) -> bool {
        if self.standby() != Standby::Off {
            return false;
        }
        let live = self.live.lock().unwrap();
        live.connected && live.version >= CLIPBOARD_SINCE
    }

    /// The connection, if the clipboard is usable. Should another one take its
    /// place between the two steps, what is sent here is lost.
    fn clipboard_host(&self) -> Option<Arc<Outbox>> {
        self.host_with_clipboard().filter(|_| self.clipboard_usable())
    }

    /// The same also while the clipboard rests.
    fn host_with_clipboard(&self) -> Option<Arc<Outbox>> {
        let host = self.outbox.lock().unwrap().clone();
        host.filter(|_| self.clipboard_known())
    }

    /// Puts what was copied on this Mac on the host's clipboard.
    pub fn send_clipboard(&self) {
        if let (Some(here), Some(host)) = (self.clipboard.here.get(), self.clipboard_host()) {
            here.give(Whose { host: Arc::downgrade(&host), sync: None });
        }
    }

    /// Puts what was copied on the host on this Mac's clipboard.
    pub fn fetch_clipboard(&self) {
        if let Some(host) = self.clipboard_host() {
            host.request_clipboard();
        }
    }

    pub fn clipboard_automatic(&self) -> bool {
        self.clipboard.sync.lock().unwrap().is_some()
    }

    /// From now on, or no longer, what is copied on either Mac goes to the
    /// other. What was copied before stays where it is.
    pub fn set_clipboard_automatic(&self, on: bool) {
        *self.clipboard.sync.lock().unwrap() = on.then(Arc::default);
        if let Some(host) = self.host_with_clipboard() {
            host.send(&Message::WatchClipboard { on });
            self.watch_own_clipboard(&host);
            self.notice(if on { "Clipboard sync is on" } else { "Clipboard sync is off" });
        }
    }

    /// The host has said hello, or goes on after a pause.
    pub(super) fn clipboard_connected(&self) {
        *self.clipboard.rests.lock().unwrap() = self.clipboard_rests();
        if let Some(host) = self.host_with_clipboard().filter(|_| self.clipboard_automatic()) {
            host.send(&Message::WatchClipboard { on: true });
            self.watch_own_clipboard(&host);
        }
    }

    /// The host was locked or unlocked, or Desktop switched on or off. The host
    /// goes by the same and remembers what it was told to watch.
    pub(super) fn clipboard_follows(&self) {
        let rests = self.clipboard_rests();
        if std::mem::replace(&mut *self.clipboard.rests.lock().unwrap(), rests) == rests {
            return;
        }
        if let Some(host) = self.host_with_clipboard() {
            self.watch_own_clipboard(&host);
        }
    }

    /// Nothing copied from now on may go to whichever host is next.
    pub(super) fn clipboard_disconnected(&self) {
        if let Some(here) = self.clipboard.here.get() {
            here.watch(None);
        }
    }

    /// For `host`, as long as it is connected, the user wants it and the
    /// clipboard does not rest.
    fn watch_own_clipboard(&self, host: &Arc<Outbox>) {
        if let Some(here) = self.clipboard.here.get() {
            here.watch(self.by_itself(host).filter(|_| !self.clipboard_rests()));
        }
    }

    /// `None` unless the user has switched automatic sending on.
    fn by_itself(&self, host: &Arc<Outbox>) -> Option<Whose> {
        let sync = self.clipboard.sync.lock().unwrap().as_ref().map(Arc::downgrade)?;
        Some(Whose { host: Arc::downgrade(host), sync: Some(sync) })
    }

    /// Takes in what the host says about its clipboard until the connection
    /// ends.
    pub(super) fn read_host_clipboard(&self, mut reader: impl Read) {
        let mut received = 0;
        loop {
            let Ok(message) = read_message(&mut reader) else { return };
            received += 1;
            // Otherwise it left before a pause, however late it comes.
            if let Some(host) = self.clipboard_from(received).filter(|_| self.clipboard_known()) {
                match message {
                    Message::Clipboard { text } => self.on_host_clipboard(&host, text),
                    Message::NoClipboard(why) => self.on_no_host_clipboard(&host, why),
                    _ => {}
                }
            }
        }
    }

    fn on_host_clipboard(&self, host: &Arc<Outbox>, text: String) {
        if let (Some(here), Some(whose)) = (self.clipboard.here.get(), self.welcome(host)) {
            here.put(text, whose);
        }
    }

    /// On whose account a text from `host` is taken: one that was asked for,
    /// or any while the user has automatic sending on. `None` for one that
    /// comes unasked.
    fn welcome(&self, host: &Arc<Outbox>) -> Option<Whose> {
        if host.clipboard_answered() {
            return Some(Whose { host: Arc::downgrade(host), sync: None });
        }
        self.by_itself(host)
    }

    fn on_no_host_clipboard(&self, host: &Outbox, why: NoClipboard) {
        host.clipboard_answered();
        if self.clipboard_rests() {
            return self.notice(RESTS);
        }
        self.notice(match why {
            NoClipboard::Nothing => "No text on the host's clipboard",
            NoClipboard::TooLong => "The host's clipboard is too long to fetch",
            NoClipboard::Denied => "macOS on the host does not let MacControl read the clipboard",
        });
    }

    fn on_own_clipboard(&self, whose: &Whose, told: Told) {
        let Some(host) = whose.host.upgrade() else { return };
        match told {
            // The host would drop it.
            Told::Text(_) if self.clipboard_rests() => self.notice(RESTS),
            Told::Text(text) => {
                let characters = text.chars().count();
                if host.send_clipboard(text) {
                    self.notice(format!("Clipboard sent: {}", counted(characters)));
                }
            }
            Told::Put(characters) => self.notice(format!("Clipboard received: {}", counted(characters))),
            Told::NotPut => self.notice("macOS did not take the host's clipboard"),
            Told::Nothing => self.notice("No text on this Mac's clipboard"),
            Told::TooLong => self.notice("This Mac's clipboard is too long to send"),
            Told::Denied => self.notice("macOS does not let MacControl read the clipboard"),
        }
    }
}

fn counted(characters: usize) -> String {
    format!("{characters} character{}", if characters == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests;
