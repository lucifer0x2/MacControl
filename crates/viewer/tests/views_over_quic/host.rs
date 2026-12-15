//! A host at the other end of a real connection on this machine, played by the
//! test, and what the link tells and shows.

use macremote_proto::video::{self, FrameInfo, FrameKind, StreamHeader};
use macremote_proto::{read_message, write_message, Message, Size, ViewKey, PROTOCOL_VERSION, VIEWS_SINCE};
use macremote_transport::{loopback, ssh, Connection, Datagrams, FrameStreams, Handle, Options, Views, Writer};
use macremote_viewer::display::{FrameSink, ShowError};
use macremote_viewer::net::{Dial, Link, Ui, WindowEnd};
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const SOON: Duration = Duration::from_secs(20);

/// Connects to a host on this machine as often as the link asks, and hands the
/// host's end of each connection to the test.
pub struct Loopback {
    host_views: Views,
    asked_for: Sender<Views>,
    hosts: Sender<Connection>,
    /// Each attempt waits for one of these.
    may_dial: Option<Mutex<Receiver<()>>>,
}

impl Loopback {
    /// Like an ssh that takes its time: for as long as the test wants.
    pub fn held_up(self) -> (Loopback, Sender<()>) {
        let (go, go_on) = mpsc::channel();
        (Loopback { may_dial: Some(Mutex::new(go_on)), ..self }, go)
    }
}

pub struct Dialled {
    /// What the link wanted of each connection.
    pub asked_for: Receiver<Views>,
    hosts: Receiver<Connection>,
}

pub fn loopback(host_views: Views) -> (Loopback, Dialled) {
    let ((asking, asked_for), (to_test, hosts)) = (mpsc::channel(), mpsc::channel());
    (Loopback { host_views, asked_for: asking, hosts: to_test, may_dial: None }, Dialled { asked_for, hosts })
}

impl Dial for Loopback {
    fn host(&self) -> &str {
        "this machine"
    }

    fn dial(&self, views: Views, _: &dyn Fn(&str), _: Arc<dyn ssh::Attendant>) -> io::Result<Connection> {
        let _ = self.asked_for.send(views);
        if let Some(may_dial) = &self.may_dial {
            let _ = may_dial.lock().unwrap().recv();
        }
        let options = |views| Options { views, ..Options::default() };
        let (viewer, host) = loopback::connect(&options(views), &options(self.host_views));
        if let Ok(host) = host {
            let _ = self.hosts.send(host);
        }
        viewer
    }

    fn pause(&self) -> Duration {
        Duration::from_millis(10)
    }
}

impl Dialled {
    pub fn host(&self) -> Host {
        Host::new(self.hosts.recv_timeout(SOON).expect("a connection in time"))
    }

    pub fn no_host(&self) -> bool {
        self.hosts.try_recv().is_err()
    }
}

pub struct Host {
    pub handle: Handle,
    heard: Receiver<Message>,
    writer: Mutex<Writer>,
    datagrams: Datagrams,
    frames: FrameStreams,
}

/// How a frame travels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    OrderedStream,
    Datagrams,
    OwnStream,
}

impl Host {
    fn new(connection: Connection) -> Host {
        let views = connection.has_views();
        let Connection { mut reader, writer, datagrams, frames, handle, .. } = connection;
        let (hear, heard) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(message) = read_message(&mut reader) {
                // Comes every now and then, whatever else happens.
                let feedback = matches!(&message, Message::Feedback(_))
                    || matches!(&message, Message::View { message, .. } if matches!(**message, Message::Feedback(_)));
                if !feedback && hear.send(message).is_err() {
                    return;
                }
            }
        });
        let host = Host { handle, heard, writer: Mutex::new(writer), datagrams, frames };
        let version = if views { VIEWS_SINCE } else { PROTOCOL_VERSION };
        let hello = Message::Hello { version, width: 2, height: 2, locked: false };
        // The viewer may be gone already.
        let _ = write_message(&mut *host.writer.lock().unwrap(), &hello);
        host
    }

    pub fn says(&self, message: Message) {
        write_message(&mut *self.writer.lock().unwrap(), &message).unwrap();
    }

    /// The next message, apart from feedback.
    pub fn hears(&self) -> Message {
        self.heard.recv_timeout(SOON).expect("a message in time")
    }

    /// Whether the viewer ends the connection, in time.
    pub fn is_left(&self) -> bool {
        let started = Instant::now();
        while !self.handle.is_closed() && started.elapsed() < SOON {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.handle.is_closed()
    }

    pub fn hears_now(&self) -> Option<Message> {
        self.heard.try_recv().ok()
    }

    pub fn starts(&self) -> ViewKey {
        match self.hears() {
            Message::StartView(start) => {
                self.says(Message::ViewStarted { key: start.key, pixels: Size::new(2, 2).unwrap() });
                start.key
            }
            other => panic!("{other:?} instead of a start"),
        }
    }

    /// Sends a key frame that is also told by its capture time.
    pub fn shows(&self, key: Option<ViewKey>, number: u32, by: By) {
        self.shows_at(key, number, number.into(), by);
    }

    pub fn shows_at(&self, key: Option<ViewKey>, number: u32, capture_us: u64, by: By) {
        let info = FrameInfo { number, chain: number, capture_us, kind: FrameKind::Key, confirm: false };
        self.sends(key, info, &[vec![1]], &[7; 3000], by);
    }

    /// `parameter_sets` are for a key frame, and go with it.
    pub fn sends(&self, key: Option<ViewKey>, info: FrameInfo, parameter_sets: &[Vec<u8>], data: &[u8], by: By) {
        let keyframe = info.kind == FrameKind::Key;
        let parameter_sets = parameter_sets.to_vec();
        let config = Message::VideoConfig { width: 2, height: 2, fps: 60, parameter_sets };
        let body = if keyframe { video::key_body(&config, data) } else { data.to_vec() };
        let about = |message: Message| match key {
            Some(key) => message.in_view(key),
            None => message,
        };
        let FrameInfo { number, capture_us, .. } = info;
        match by {
            By::OrderedStream => {
                if keyframe {
                    self.says(about(config));
                }
                self.says(about(Message::VideoFrame { number, capture_us, keyframe, data: data.to_vec() }));
            }
            By::Datagrams => {
                let pieces = match key {
                    Some(key) => video::split_in_view(key, &info, &body, self.datagrams.max_len()),
                    None => video::split(&info, &body, self.datagrams.max_len()),
                };
                pieces.into_iter().for_each(|piece| self.datagrams.send(piece).unwrap());
            }
            By::OwnStream => {
                let header = StreamHeader { info, body_len: body.len() as u32 }.encode();
                let prefix = key.map(ViewKey::prefix);
                let parts = [prefix.as_ref().map_or(&[][..], |prefix| prefix), &header, &body];
                self.frames.lane().send(number.into(), &parts).unwrap();
            }
        }
    }
}

/// Reports each picture by its view, if it was told, and its capture time.
pub struct Sink {
    shown: Sender<Shown>,
    view: Option<ViewKey>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Cleared,
    Picture(Option<ViewKey>, u64),
}

pub fn sink() -> (Box<Sink>, Receiver<Shown>) {
    let (shown, given) = mpsc::channel();
    (Box::new(Sink { shown, view: None }), given)
}

impl FrameSink for Sink {
    fn configure(&mut self, _: &[Vec<u8>]) -> Result<(), ShowError> {
        Ok(())
    }
    fn announce(&mut self, key: ViewKey, _number: u32) {
        self.view = Some(key);
    }
    fn show(&mut self, _: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let _ = self.shown.send(Shown::Picture(self.view.take(), capture_us));
        Ok(())
    }
    fn clear(&mut self) {
        let _ = self.shown.send(Shown::Cleared);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Connected(bool),
    Failed(String),
    ViewsMissing,
    Views,
    Ended(WindowEnd),
}

pub struct Teller(Sender<Told>);

impl Ui for Teller {
    fn hello(&self, _width: u32, _height: u32) {}
    fn status(&self, _text: String) {}
    fn connected(&self, connected: bool) {
        let _ = self.0.send(Told::Connected(connected));
    }
    fn failed(&self, error: String) {
        let _ = self.0.send(Told::Failed(error));
    }
    fn sign_in(&self, _url: &str) {}
    fn views_missing(&self) {
        let _ = self.0.send(Told::ViewsMissing);
    }
    fn views(&self) {
        let _ = self.0.send(Told::Views);
    }
    fn window_ended(&self, why: WindowEnd) {
        let _ = self.0.send(Told::Ended(why));
    }
}

/// A link with a sink for Desktop, and what becomes of both.
pub struct Viewer {
    pub link: Arc<Link>,
    pub desktop: Receiver<Shown>,
    pub told: Receiver<Told>,
}

impl Viewer {
    pub fn new() -> Viewer {
        let link = Link::new();
        let ((sink, desktop), (tell, told)) = (sink(), mpsc::channel());
        link.start(Some(sink), Arc::new(Teller(tell)));
        Viewer { link, desktop, told }
    }

    pub fn waits_for(&self, wanted: Told) {
        let started = Instant::now();
        while self.told.recv_timeout(SOON).expect("it is told in time") != wanted {
            assert!(started.elapsed() < SOON, "never {wanted:?}");
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.link.disconnect();
    }
}
