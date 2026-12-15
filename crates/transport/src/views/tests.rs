//! Both sides of the agreement, over real signalling channels on this machine.

use super::*;
use crate::loopback::{channels, connect, local};
use crate::signal::{Channel, Signal, FINGERPRINT_LEN, VERSION};
use crate::{answer, offer, Connection, Options};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);

fn options(views: Views) -> Options {
    Options { views, ..Options::default() }
}

fn agreed(viewer: Views, host: Views) -> (Connection, Connection) {
    let (viewing, hosting) = connect(&options(viewer), &options(host));
    (viewing.unwrap(), hosting.unwrap())
}

#[test]
fn a_connection_has_views_only_when_both_sides_offered_them() {
    use Views::{Off, Offered, Required};
    for (viewer, host, views) in [
        (Required, Offered, true),
        (Offered, Offered, true),
        (Offered, Off, false),
        (Off, Offered, false),
        (Off, Off, false),
    ] {
        let (mut viewing, mut hosting) = agreed(viewer, host);
        assert_eq!((viewing.has_views(), hosting.has_views()), (views, views), "{viewer:?} and {host:?}");
        assert_eq!(hosting.handle.clone().has_views(), views);
        hosting.writer.write_all(b"hello").unwrap();
        let mut hello = [0; 5];
        viewing.reader.read_exact(&mut hello).unwrap();
        assert_eq!(&hello, b"hello");
    }
}

#[test]
fn nothing_is_offered_unless_asked_for() {
    assert_eq!(Options::default().views, Views::Off);
}

/// A host before there were views: reads the offer, answers, and hears that
/// the viewer gave up.
fn older_host(mut channel: Channel) -> io::Error {
    assert!(matches!(channel.receive(WAIT, "offer"), Ok(Signal::Offer { .. })));
    channel.send(&Signal::Answer { version: VERSION, fingerprint: [7; FINGERPRINT_LEN], views: false }).unwrap();
    channel.receive(WAIT, "the viewer's next step").unwrap_err()
}

#[test]
fn a_viewer_that_requires_views_tells_an_older_host_goodbye_before_looking_for_a_path() {
    let (viewer_end, host_end) = channels().unwrap();
    let hosting = std::thread::spawn(move || older_host(host_end));
    let steps = RefCell::new(Vec::new());
    let log = |line: &str| steps.borrow_mut().push(line.to_string());
    // No STUN server could answer here: asking one would be another error.
    let mut required = options(Views::Required);
    required.path.stun_servers.clear();
    let error = offer(viewer_end, &required, &log).err().expect("no connection without views");
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert!(ViewsMissing::caused(&error));
    assert_eq!(error.to_string(), "remote windows need a newer MacControl on the other Mac");
    assert!(steps.borrow().is_empty(), "{steps:?}");
    // The first thing the host hears after its answer, with the reason.
    let heard = hosting.join().unwrap().to_string();
    assert!(heard.contains("gave up") && heard.contains("newer MacControl"), "{heard}");
}

#[test]
fn a_host_that_requires_views_turns_an_older_viewer_away_at_once() {
    let (mut viewer_end, host_end) = channels().unwrap();
    viewer_end.send(&Signal::Offer { version: VERSION, nonce: [1; 16], token: [2; 32], views: false }).unwrap();
    let error = answer(host_end, &options(Views::Required), &|_| {}).err().expect("no connection without views");
    assert!(ViewsMissing::caused(&error));
    let heard = viewer_end.receive(WAIT, "answer").unwrap_err();
    assert!(heard.to_string().contains("newer MacControl"));
    assert!(!ViewsMissing::caused(&heard), "only the side that requires them knows it as this");
}

#[test]
fn other_failures_are_not_taken_for_missing_views() {
    let (viewer_end, host_end) = channels().unwrap();
    drop(host_end);
    let error = offer(viewer_end, &local(&options(Views::Required)), &|_| {}).err().unwrap();
    assert!(!ViewsMissing::caused(&error), "{error}");
    assert!(!ViewsMissing::caused(&io::ErrorKind::Unsupported.into()));
}
