use super::super::tests::{connect, Sent};
use super::*;
use macremote_proto::PROTOCOL_VERSION;

/// A link to a host of `version`, and what it sends there.
fn connected(version: u16) -> (Arc<Link>, Sent) {
    let link = Link::new();
    let sent = connect(&link, version);
    (link, sent)
}

fn asked_for(link: &Link) -> Whose {
    Whose { host: Arc::downgrade(&link.clipboard_host().unwrap()), sync: None }
}

#[test]
fn nothing_is_automatic_until_the_user_says_so() {
    let (link, sent) = connected(PROTOCOL_VERSION);
    link.clipboard_connected();
    assert!(!link.clipboard_automatic());
    assert_eq!(sent.messages(), []);
    link.set_clipboard_automatic(true);
    assert_eq!(sent.messages(), [Message::WatchClipboard { on: true }]);
    // The setting is told again to the host of the next connection.
    link.clipboard_connected();
    assert_eq!(sent.messages(), [Message::WatchClipboard { on: true }]);
    link.set_clipboard_automatic(false);
    link.clipboard_connected();
    assert_eq!(sent.messages(), [Message::WatchClipboard { on: false }]);
}

#[test]
fn an_older_host_gets_no_message_it_does_not_know() {
    let (link, sent) = connected(CLIPBOARD_SINCE - 1);
    assert!(!link.clipboard_usable());
    link.set_clipboard_automatic(true);
    link.fetch_clipboard();
    link.send_clipboard();
    link.clipboard_connected();
    assert_eq!(sent.messages(), []);
    assert_eq!(sent.bulk(), []);
}

#[test]
fn what_is_copied_here_goes_to_the_host_apart_from_the_messages() {
    let (link, sent) = connected(PROTOCOL_VERSION);
    link.on_own_clipboard(&asked_for(&link), Told::Text("chào".into()));
    assert_eq!(sent.messages(), [Message::ClipboardComing]);
    assert_eq!(sent.bulk(), [Message::Clipboard { text: "chào".into() }]);
    link.on_own_clipboard(&asked_for(&link), Told::Nothing);
    assert_eq!(sent.messages(), []);
    assert_eq!(sent.bulk(), []);
}

#[test]
fn what_was_read_for_one_host_does_not_go_to_the_next() {
    for next in [PROTOCOL_VERSION, CLIPBOARD_SINCE - 1] {
        let (link, _first) = connected(PROTOCOL_VERSION);
        let first = asked_for(&link);
        let second = connect(&link, next);
        assert!(!first.holds());
        link.on_own_clipboard(&first, Told::Text("for the first".into()));
        assert_eq!(second.messages(), []);
        assert_eq!(second.bulk(), []);
    }
}

#[test]
fn switching_automatic_off_ends_what_happens_by_itself_but_not_what_was_asked_for() {
    let (link, _sent) = connected(PROTOCOL_VERSION);
    let host = link.clipboard_host().unwrap();
    assert!(link.by_itself(&host).is_none());
    link.set_clipboard_automatic(true);
    link.fetch_clipboard();
    // One read here and two texts from the host wait for macOS.
    let copied = link.by_itself(&host).unwrap();
    let fetched = link.welcome(&host).unwrap();
    let unasked = link.welcome(&host).unwrap();
    assert!(copied.holds() && fetched.holds() && unasked.holds());
    link.set_clipboard_automatic(false);
    assert!(!copied.holds() && !unasked.holds());
    assert!(fetched.holds());
    assert!(link.welcome(&host).is_none(), "nobody asked");
    // Nor does switching it on again bring them back.
    link.set_clipboard_automatic(true);
    assert!(!copied.holds() && !unasked.holds());
}

#[test]
fn the_hosts_clipboard_is_taken_once_for_every_time_it_was_asked_for() {
    let (link, sent) = connected(PROTOCOL_VERSION);
    for _ in 0..3 {
        link.fetch_clipboard();
    }
    assert_eq!(sent.messages(), vec![Message::RequestClipboard; 3]);
    let host = link.clipboard_host().unwrap();
    link.on_host_clipboard(&host, "first".into());
    link.on_no_host_clipboard(&host, NoClipboard::Nothing);
    assert!(host.clipboard_answered(), "the third is still to come");
    assert!(!host.clipboard_answered(), "a fourth would be unasked");
}

#[test]
fn a_request_to_one_host_lets_the_next_send_nothing() {
    let (link, _first) = connected(PROTOCOL_VERSION);
    link.fetch_clipboard();
    let _second = connect(&link, PROTOCOL_VERSION);
    assert!(!link.clipboard_host().unwrap().clipboard_answered());
}
