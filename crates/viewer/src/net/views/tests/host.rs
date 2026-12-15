//! A host with views, played by the test: what it hears and what it says on the
//! ordered stream. Video on its other ways needs a real connection, see
//! `tests/views_over_quic.rs`.

use super::super::super::tests::{connect, Sent};
use super::super::*;
use crate::display::{FrameSink, ShowError};
use macremote_proto::{write_message, Size, VIEWS_SINCE};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

pub const SOON: Duration = Duration::from_secs(5);

/// What the user interface is told, apart from figures.
#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    Size(u32, u32),
    Connected,
    Standby,
    Views,
    Ended(WindowEnd),
}

struct Teller(Sender<Told>);

impl Ui for Teller {
    fn hello(&self, width: u32, height: u32) {
        let _ = self.0.send(Told::Size(width, height));
    }
    fn status(&self, _text: String) {}
    fn connected(&self, _connected: bool) {
        let _ = self.0.send(Told::Connected);
    }
    fn failed(&self, _error: String) {}
    fn sign_in(&self, _url: &str) {}
    fn standby(&self) {
        let _ = self.0.send(Told::Standby);
    }
    fn views(&self) {
        let _ = self.0.send(Told::Views);
    }
    fn window_ended(&self, why: WindowEnd) {
        let _ = self.0.send(Told::Ended(why));
    }
}

pub struct Host {
    pub link: Arc<Link>,
    pub sent: Sent,
    pub told: Receiver<Told>,
    stream: UnixStream,
    locked: bool,
}

impl Host {
    pub fn connected_to(link: &Arc<Link>) -> Host {
        let sent = connect(link, VIEWS_SINCE);
        let (stream, theirs) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        let reading = link.clone();
        std::thread::spawn(move || reading.read_stream(theirs, &Teller(tell), Instant::now()));
        Host { link: link.clone(), sent, told, stream, locked: false }
    }

    pub fn new() -> Host {
        Host::connected_to(&Link::new())
    }

    pub fn says(&mut self, message: Message) {
        write_message(&mut self.stream, &message).unwrap();
    }

    /// Returns once the link has taken in all that was said so far.
    pub fn is_heard(&mut self) {
        while self.told.try_recv().is_ok() {}
        self.says(Message::Hello { version: VIEWS_SINCE, width: 1, height: 1, locked: self.locked });
        self.waits_for(Told::Connected);
    }

    pub fn waits_for(&self, wanted: Told) {
        while self.told.recv_timeout(SOON).expect("it is told in time") != wanted {}
    }

    pub fn locks(&mut self, locked: bool) {
        self.locked = locked;
        self.says(Message::State { locked, bitrate_bps: 0 });
        self.is_heard();
    }

    /// Pauses and has the user resume, with the host's screen as given then.
    pub fn pauses_and_resumes(&mut self, locked: bool) {
        self.locked = locked;
        self.link.pause(false);
        self.says(Message::Paused { first_frame: 70, clipboard_sent: 0, locked: false, lock_failed: false });
        self.waits_for(Told::Standby);
        self.link.resume();
        self.says(Message::Resumed { locked });
        self.waits_for(Told::Standby);
        self.is_heard();
    }

    /// A key frame on the ordered stream.
    pub fn shows(&mut self, key: ViewKey, number: u32) {
        let config = Message::VideoConfig { width: 2, height: 2, fps: 60, parameter_sets: vec![] };
        self.says(config.in_view(key));
        let frame = Message::VideoFrame { number, capture_us: number.into(), keyframe: true, data: vec![1] };
        self.says(frame.in_view(key));
    }
}

/// The key of the one view that these messages start.
pub fn started(messages: &[Message]) -> ViewKey {
    let keys: Vec<_> = messages
        .iter()
        .filter_map(|message| match message {
            Message::StartView(start) => Some(start.key),
            _ => None,
        })
        .collect();
    assert_eq!(keys.len(), 1, "{messages:?}");
    keys[0]
}

pub fn size(width: u32, height: u32) -> Size {
    Size::new(width, height).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Shown {
    Cleared,
    /// The view if it was announced, and the frame.
    Frame(Option<ViewKey>, u64),
}

/// Says what it is given and, if it is slow, waits until it may go on.
pub struct Sink {
    shown: Sender<Shown>,
    go_on: Option<Receiver<()>>,
    announced: Option<ViewKey>,
}

impl Sink {
    pub fn new() -> (Box<Sink>, Receiver<Shown>) {
        let (shown, given) = mpsc::channel();
        (Box::new(Sink { shown, go_on: None, announced: None }), given)
    }

    pub fn slow() -> (Box<Sink>, Receiver<Shown>, Sender<()>) {
        let ((mut sink, given), (go, go_on)) = (Sink::new(), mpsc::channel());
        sink.go_on = Some(go_on);
        (sink, given, go)
    }
}

impl FrameSink for Sink {
    fn configure(&mut self, _: &[Vec<u8>]) -> Result<(), ShowError> {
        Ok(())
    }
    fn announce(&mut self, key: ViewKey, _number: u32) {
        self.announced = Some(key);
    }
    fn show(&mut self, _: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let _ = self.shown.send(Shown::Frame(self.announced.take(), capture_us));
        if let Some(go_on) = &self.go_on {
            let _ = go_on.recv();
        }
        Ok(())
    }
    fn clear(&mut self) {
        let _ = self.shown.send(Shown::Cleared);
    }
}
