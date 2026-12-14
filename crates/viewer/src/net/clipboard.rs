//! The clipboard between this Mac and the host: sent or fetched when the user
//! says so, or kept the same on both by itself once the user switches that on.

use super::Link;
use macremote_clipboard::{Clipboard, Told};
use macremote_proto::{Message, NoClipboard, CLIPBOARD_SINCE};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(super) struct Shared {
    here: OnceLock<Clipboard>,
    /// The user's setting. Off at every start; it outlasts a connection.
    automatic: AtomicBool,
    /// The user asked for the host's clipboard and it has not come yet.
    asked: AtomicBool,
}

impl Link {
    pub(super) fn start_clipboard(self: &Arc<Self>) {
        let link = Arc::downgrade(self);
        let here = Clipboard::start(move |told| {
            if let Some(link) = link.upgrade() {
                link.on_own_clipboard(told);
            }
        });
        let _ = self.clipboard.here.set(here);
    }

    /// Whether a host is connected that knows about the clipboard.
    pub fn clipboard_usable(&self) -> bool {
        let live = self.live.lock().unwrap();
        live.connected && live.version >= CLIPBOARD_SINCE
    }

    /// Puts what was copied on this Mac on the host's clipboard.
    pub fn send_clipboard(&self) {
        if let Some(here) = self.clipboard.here.get().filter(|_| self.clipboard_usable()) {
            here.give();
        }
    }

    /// Puts what was copied on the host on this Mac's clipboard.
    pub fn fetch_clipboard(&self) {
        if self.clipboard_usable() {
            self.clipboard.asked.store(true, SeqCst);
            self.send(&Message::RequestClipboard);
        }
    }

    pub fn clipboard_automatic(&self) -> bool {
        self.clipboard.automatic.load(SeqCst)
    }

    /// From now on, or no longer, what is copied on either Mac goes to the
    /// other. What was copied before stays where it is.
    pub fn set_clipboard_automatic(&self, on: bool) {
        self.clipboard.automatic.store(on, SeqCst);
        if self.clipboard_usable() {
            self.send(&Message::WatchClipboard { on });
            self.watch_own_clipboard(on);
            self.notice(if on { "Clipboard sync is on" } else { "Clipboard sync is off" });
        }
    }

    /// The host has said hello.
    pub(super) fn clipboard_connected(&self) {
        self.clipboard.asked.store(false, SeqCst);
        if self.clipboard_automatic() && self.clipboard_usable() {
            self.send(&Message::WatchClipboard { on: true });
            self.watch_own_clipboard(true);
        }
    }

    /// Nothing copied from now on may go to whichever host is next.
    pub(super) fn clipboard_disconnected(&self) {
        self.watch_own_clipboard(false);
    }

    fn watch_own_clipboard(&self, on: bool) {
        if let Some(here) = self.clipboard.here.get() {
            here.watch(on);
        }
    }

    /// Text from the host. One that sends it unasked is not listened to.
    pub(super) fn on_host_clipboard(&self, text: String) {
        let asked = self.clipboard.asked.swap(false, SeqCst);
        if let Some(here) = self.clipboard.here.get().filter(|_| asked || self.clipboard_automatic()) {
            here.put(text);
        }
    }

    pub(super) fn on_no_host_clipboard(&self, why: NoClipboard) {
        self.clipboard.asked.store(false, SeqCst);
        self.notice(match why {
            NoClipboard::Nothing => "No text on the host's clipboard",
            NoClipboard::TooLong => "The host's clipboard is too long to fetch",
            NoClipboard::Denied => "macOS on the host does not let MacRemote read the clipboard",
        });
    }

    fn on_own_clipboard(&self, told: Told) {
        match told {
            Told::Text(text) => {
                let characters = text.chars().count();
                self.send(&Message::Clipboard { text });
                self.notice(format!("Clipboard sent: {}", counted(characters)));
            }
            Told::Put(characters) => self.notice(format!("Clipboard received: {}", counted(characters))),
            Told::Nothing => self.notice("No text on this Mac's clipboard"),
            Told::TooLong => self.notice("This Mac's clipboard is too long to send"),
            Told::Denied => self.notice("macOS does not let MacRemote read the clipboard"),
        }
    }
}

fn counted(characters: usize) -> String {
    format!("{characters} character{}", if characters == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::PROTOCOL_VERSION;
    use std::sync::mpsc::{self, Receiver};

    /// A link to a host of `version`, and what it sends there.
    fn connected(version: u16) -> (Arc<Link>, Receiver<Vec<u8>>) {
        let link = Link::new();
        let (outbox, sent) = mpsc::channel();
        *link.outbox.lock().unwrap() = Some(outbox);
        let mut live = link.live.lock().unwrap();
        (live.connected, live.version) = (true, version);
        drop(live);
        (link, sent)
    }

    fn messages(sent: &Receiver<Vec<u8>>) -> Vec<Message> {
        sent.try_iter().map(|bytes| Message::decode(&bytes[4..]).unwrap()).collect()
    }

    #[test]
    fn nothing_is_automatic_until_the_user_says_so() {
        let (link, sent) = connected(PROTOCOL_VERSION);
        link.clipboard_connected();
        assert!(!link.clipboard_automatic());
        assert_eq!(messages(&sent), []);
        link.set_clipboard_automatic(true);
        assert_eq!(messages(&sent), [Message::WatchClipboard { on: true }]);
        // The setting is told again to the host of the next connection.
        link.clipboard_connected();
        assert_eq!(messages(&sent), [Message::WatchClipboard { on: true }]);
        link.set_clipboard_automatic(false);
        link.clipboard_connected();
        assert_eq!(messages(&sent), [Message::WatchClipboard { on: false }]);
    }

    #[test]
    fn an_older_host_gets_no_message_it_does_not_know() {
        let (link, sent) = connected(CLIPBOARD_SINCE - 1);
        assert!(!link.clipboard_usable());
        link.set_clipboard_automatic(true);
        link.fetch_clipboard();
        link.send_clipboard();
        link.clipboard_connected();
        assert_eq!(messages(&sent), []);
    }

    #[test]
    fn what_is_copied_here_goes_to_the_host() {
        let (link, sent) = connected(PROTOCOL_VERSION);
        link.on_own_clipboard(Told::Text("chào".into()));
        assert_eq!(messages(&sent), [Message::Clipboard { text: "chào".into() }]);
        link.on_own_clipboard(Told::Nothing);
        assert_eq!(messages(&sent), []);
    }

    #[test]
    fn the_hosts_clipboard_is_taken_once_for_every_time_it_was_asked_for() {
        let (link, sent) = connected(PROTOCOL_VERSION);
        link.fetch_clipboard();
        assert_eq!(messages(&sent), [Message::RequestClipboard]);
        assert!(link.clipboard.asked.load(SeqCst));
        link.on_host_clipboard("first".into());
        assert!(!link.clipboard.asked.load(SeqCst), "a second one would be unasked");
    }
}
