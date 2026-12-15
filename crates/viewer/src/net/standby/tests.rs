use super::super::tests::{connect, Sent};
use super::*;
use macremote_proto::{write_message, InputEvent, MaxRes, PROTOCOL_VERSION};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(5);
const RESUME: [Message; 2] =
    [Message::MaxResolution { cap: MaxRes::Auto, view_width: 0, view_height: 0 }, Message::Resume];

const RESUMING: Standby = Standby::Resuming { lock_failed: false };

/// Says that something has changed, for the test to look at.
struct Told(Sender<()>);

/// Keeps the status text.
#[derive(Default)]
struct Status(Mutex<String>);

impl Ui for Status {
    fn hello(&self, _width: u32, _height: u32) {}
    fn status(&self, text: String) {
        *self.0.lock().unwrap() = text;
    }
    fn connected(&self, _connected: bool) {}
    fn failed(&self, _error: String) {}
    fn sign_in(&self, _url: &str) {}
}

impl Ui for Told {
    fn hello(&self, _width: u32, _height: u32) {}
    fn status(&self, _text: String) {}
    fn connected(&self, _connected: bool) {}
    fn failed(&self, _error: String) {}
    fn sign_in(&self, _url: &str) {}
    fn standby(&self) {
        let _ = self.0.send(());
    }
}

/// A connection to a host that the test plays, with the thread that reads what
/// the host says.
struct Host {
    link: Arc<Link>,
    sent: Sent,
    stream: UnixStream,
    changed: Receiver<()>,
}

fn host(version: u16) -> Host {
    let link = Link::new();
    let sent = connect(&link, version);
    let (stream, theirs) = UnixStream::pair().unwrap();
    let (tell, changed) = mpsc::channel();
    let reading = link.clone();
    std::thread::spawn(move || reading.read_stream(theirs, &Told(tell), Instant::now()));
    Host { link, sent, stream, changed }
}

impl Host {
    fn says(&mut self, message: Message) {
        write_message(&mut self.stream, &message).unwrap();
    }

    /// Where the link stands once it has heard of a change.
    fn after_a_change(&self) -> Standby {
        self.changed.recv_timeout(SOON).expect("a change in time");
        self.link.standby()
    }

    fn pauses(&mut self, first_frame: u32, clipboard_sent: u32) {
        assert_eq!(self.sent.messages(), [Message::Pause { lock_screen: false }]);
        self.says(Message::Paused { first_frame, clipboard_sent, locked: false, lock_failed: false });
        assert_eq!(self.after_a_change(), Standby::On { locked: false, lock_failed: false });
    }

    fn resumes(&mut self) {
        assert_eq!(self.sent.messages(), RESUME);
        self.says(Message::Resumed { locked: false });
        assert_eq!(self.after_a_change(), Standby::Off);
    }

    /// A key frame on the stream, which none has to follow.
    fn shows(&mut self, number: u32) {
        self.says(Message::VideoConfig { width: 2, height: 2, fps: 60, parameter_sets: vec![] });
        self.says(Message::VideoFrame { number, capture_us: number as u64, keyframe: true, data: vec![1] });
    }
}

fn key(code: u16) -> Message {
    Message::Input(InputEvent::Key { code, down: true, flags: 0 })
}

/// The numbers of the pictures the decoder is given, up to `last`.
fn decoded_up_to(link: &Link, last: u32) -> Vec<u32> {
    let mut numbers = Vec::new();
    while numbers.last() != Some(&last) {
        if let super::super::decode::Work::Decode(next) = link.desktop.decoding.next() {
            numbers.push(next.picture.number);
        }
    }
    numbers
}

#[test]
fn nothing_leaves_between_pause_and_resume_and_none_of_it_later() {
    let mut host = host(PROTOCOL_VERSION);
    let link = host.link.clone();
    for round in 1..=3 {
        link.send(&key(1));
        assert_eq!(host.sent.messages(), [key(1)]);
        let late = link.outbox.lock().unwrap().clone().unwrap();
        link.pause(false);
        assert_eq!(link.standby(), Standby::Pausing);
        link.send(&key(2));
        late.send(&key(3));
        assert!(!late.send_clipboard("copied before the pause".into()));
        host.pauses(round, 0);
        link.send(&key(4));
        link.pause(true);
        assert_eq!(host.sent.messages(), [], "paused already");
        link.resume();
        link.resume();
        assert_eq!(link.standby(), RESUMING);
        late.send(&key(5));
        host.resumes();
        link.resume();
        assert_eq!(host.sent.messages(), []);
        assert_eq!(host.sent.bulk(), []);
    }
}

#[test]
fn resume_waits_for_the_host_to_have_paused() {
    let mut host = host(PROTOCOL_VERSION);
    host.link.pause(true);
    host.link.resume();
    assert_eq!(host.link.standby(), RESUMING);
    assert_eq!(host.sent.messages(), [Message::Pause { lock_screen: true }]);
    // An answer to something else does not count.
    host.says(Message::Resumed { locked: true });
    host.says(Message::Paused { first_frame: 5, clipboard_sent: 0, locked: true, lock_failed: false });
    assert_eq!(host.after_a_change(), RESUMING);
    host.resumes();
}

#[test]
fn pictures_from_before_the_pause_are_not_shown_whenever_they_come() {
    let mut host = host(PROTOCOL_VERSION);
    let link = host.link.clone();
    host.shows(0);
    assert_eq!(decoded_up_to(&link, 0), [0]);
    link.pause(false);
    host.shows(1);
    host.pauses(4, 0);
    host.shows(2);
    link.resume();
    host.shows(3);
    // The first new one may come before the host's answer.
    host.shows(4);
    host.resumes();
    host.shows(5);
    assert_eq!(decoded_up_to(&link, 5), [4, 5]);
    assert_eq!(link.first_frame(), Some(4));
}

#[test]
fn the_hosts_clipboard_from_before_the_pause_is_not_taken() {
    let mut host = host(PROTOCOL_VERSION);
    let link = host.link.clone();
    let before = link.clipboard_from(1).expect("in use");
    link.pause(false);
    assert!(link.clipboard_from(1).is_none() && !link.clipboard_usable());
    host.pauses(0, 2);
    assert!(link.clipboard_from(2).is_none());
    link.resume();
    host.resumes();
    assert!(link.clipboard_from(2).is_none(), "it comes late");
    let after = link.clipboard_from(3).expect("in use again");
    assert!(link.clipboard_usable());
    // Whoever was about to take the first one goes by a way that is closed.
    assert!(!before.is_open() && after.is_open());
}

#[test]
fn the_end_of_the_connection_lets_nothing_from_before_the_pause_through() {
    let mut host = host(PROTOCOL_VERSION);
    let link = host.link.clone();
    link.pause(false);
    host.pauses(0, 2);
    link.resume();
    let resumed = link.outbox.lock().unwrap().clone().unwrap();
    link.standby_disconnected();
    assert!(!resumed.is_open() && link.clipboard_from(1).is_none());
}

#[test]
fn clipboard_sync_rests_during_a_pause_and_goes_on_as_set_by_then() {
    let mut host = host(PROTOCOL_VERSION);
    let link = host.link.clone();
    link.set_clipboard_automatic(true);
    assert_eq!(host.sent.messages(), [Message::WatchClipboard { on: true }]);
    link.pause(false);
    host.pauses(0, 0);
    link.resume();
    assert_eq!(host.sent.messages(), RESUME);
    host.says(Message::Resumed { locked: false });
    assert_eq!(host.after_a_change(), Standby::Off);
    assert_eq!(host.sent.messages(), [Message::WatchClipboard { on: true }]);
    link.pause(false);
    host.pauses(0, 0);
    link.set_clipboard_automatic(false);
    link.resume();
    host.resumes();
    assert_eq!(host.sent.messages(), []);
}

#[test]
fn a_lock_that_failed_is_said_until_the_screen_is_locked() {
    let mut host = host(PROTOCOL_VERSION);
    host.link.pause(true);
    host.says(Message::Paused { first_frame: 0, clipboard_sent: 0, locked: false, lock_failed: true });
    assert_eq!(host.after_a_change(), Standby::On { locked: false, lock_failed: true });
    host.says(Message::State { locked: false, bitrate_bps: 0 });
    host.says(Message::State { locked: true, bitrate_bps: 0 });
    assert_eq!(host.after_a_change(), Standby::On { locked: true, lock_failed: false });
    host.says(Message::State { locked: false, bitrate_bps: 0 });
    assert_eq!(host.after_a_change(), Standby::On { locked: false, lock_failed: false });
}

#[test]
fn a_lock_that_failed_is_said_also_to_a_user_who_is_back_before_it_is_known() {
    // The screen may still lock before the host is back; then all is well.
    for locked_by_then in [false, true] {
        let mut host = host(PROTOCOL_VERSION);
        let link = host.link.clone();
        link.pause(true);
        link.resume();
        assert_eq!(link.standby(), RESUMING);
        host.says(Message::Paused { first_frame: 0, clipboard_sent: 0, locked: false, lock_failed: true });
        assert_eq!(host.after_a_change(), Standby::Resuming { lock_failed: true });
        if locked_by_then {
            host.says(Message::State { locked: true, bitrate_bps: 0 });
            assert_eq!(host.after_a_change(), RESUMING);
        }
        host.says(Message::Resumed { locked: locked_by_then });
        assert_eq!(host.after_a_change(), Standby::Off);
        let status = Status::default();
        link.tick(&status);
        assert_eq!(*status.0.lock().unwrap() == LOCK_FAILED, !locked_by_then);
    }
}

#[test]
fn a_host_that_cannot_pause_goes_on_undisturbed() {
    let host = host(STANDBY_SINCE - 1);
    assert!(!host.link.standby_usable());
    host.link.pause(true);
    host.link.resume();
    assert_eq!(host.link.standby(), Standby::Off);
    host.link.send(&key(1));
    assert_eq!(host.sent.messages(), [key(1)]);
    assert_eq!(host.link.first_frame(), Some(0));
}

#[test]
fn the_end_of_the_connection_ends_the_pause() {
    let holds_awake = |link: &Link| link.standby.0.lock().unwrap().awake.is_some();
    // Lost: whether the user was away decides what follows.
    for (resumed, on_a_break) in [(false, true), (true, false)] {
        let mut host = host(PROTOCOL_VERSION);
        host.link.pause(false);
        host.pauses(0, 0);
        if resumed {
            host.link.resume();
        }
        assert!(holds_awake(&host.link));
        assert_eq!(host.link.standby_disconnected(), on_a_break);
        assert!(!holds_awake(&host.link));
        assert_eq!(host.link.standby(), Standby::Off);
    }
    // Disconnect: at once, and the host's answers on their way change nothing.
    let host = host(PROTOCOL_VERSION);
    host.link.pause(false);
    host.link.disconnect();
    assert!(!holds_awake(&host.link));
    let answer = Paused { first_frame: 9, clipboard_sent: 9, locked: true, lock_failed: false };
    host.link.on_paused(answer, &Told(mpsc::channel().0));
    assert_eq!(host.link.standby(), Standby::Off);
    // The next connection starts as if there had been no pause.
    let next = connect(&host.link, PROTOCOL_VERSION);
    host.link.send(&key(1));
    assert_eq!(next.messages(), [key(1)]);
    assert_eq!(host.link.first_frame(), Some(0));
}

#[test]
fn this_mac_is_kept_awake_only_for_the_pause() {
    let mut host = host(PROTOCOL_VERSION);
    let link = host.link.clone();
    let awake = || link.standby.0.lock().unwrap().awake.is_some();
    assert!(!awake());
    link.pause(false);
    assert!(awake());
    host.pauses(0, 0);
    link.resume();
    assert!(awake(), "until the host is back");
    host.resumes();
    assert!(!awake());
}
