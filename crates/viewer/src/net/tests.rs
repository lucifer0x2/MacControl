//! A stand-in for a connection, for the tests of what goes to its host.

use super::outbox::Way;
use super::*;
use std::io::Write;
use std::sync::mpsc::{self, Receiver, Sender};

/// What was sent to one host.
pub struct Sent {
    messages: Receiver<Vec<u8>>,
    bulk: Receiver<Vec<u8>>,
}

struct Bulk(Sender<Vec<u8>>);

impl Write for Bulk {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.send(buf.to_vec()).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Connects `link` to a host of `version`, in place of the one it had.
pub fn connect(link: &Link, version: u16) -> Sent {
    let ((to_messages, messages), (to_bulk, bulk)) = (mpsc::channel(), mpsc::channel());
    let way = Way::new(to_messages, Bulk(to_bulk));
    let outbox = Outbox::new(way.clone());
    link.standby_connected(way);
    link.decoding.open(&outbox);
    *link.outbox.lock().unwrap() = Some(outbox);
    let mut live = link.live.lock().unwrap();
    (live.connected, live.version) = (true, version);
    Sent { messages, bulk }
}

fn decoded(bytes: Vec<u8>) -> Message {
    Message::decode(&bytes[4..]).unwrap()
}

impl Sent {
    /// The messages since the last call.
    pub fn messages(&self) -> Vec<Message> {
        self.messages.try_iter().map(decoded).collect()
    }

    pub fn next_message(&self) -> Message {
        decoded(self.messages.recv_timeout(Duration::from_secs(5)).expect("a message in time"))
    }

    /// The same for what is sent apart from the messages.
    pub fn bulk(&self) -> Vec<Message> {
        self.bulk.try_iter().map(decoded).collect()
    }
}

#[test]
fn leaving_a_host_cuts_off_whoever_still_has_something_for_it() {
    let link = Link::new();
    let sent = connect(&link, macremote_proto::PROTOCOL_VERSION);
    let late = Arc::downgrade(link.outbox.lock().unwrap().as_ref().unwrap());
    link.disconnect();
    link.send(&Message::RequestKeyframe);
    assert!(late.upgrade().is_none());
    assert_eq!(sent.messages(), []);
}
