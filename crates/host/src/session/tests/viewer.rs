//! A viewer that does what the test tells it, at the other end of real QUIC.
//! It takes video in all three ways, asks for what is missing as the real one
//! does, and notes everything in the order it came.

use crate::session::VideoMode;
use crate::synthetic::encoder::read;
use crate::synthetic::pictures::Mark;
use macremote_proto::video::{
    parse, split_key_body, Assembler, Event, Frame, FrameKind, Sequencer, Step, Timing, ViewFrames, ViewStep,
};
use macremote_proto::{read_message, write_message, Message, StartView, ViewKey};
use macremote_transport::{Connection, Datagrams, FrameEvent, FrameReceiver, Handle, Writer};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const SOON: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(5);
/// Stands for the one picture of a session without views.
pub const SOLE: ViewKey = ViewKey { view: 0, generation: 0 };

#[derive(Debug, Clone, PartialEq)]
pub enum Got {
    /// Everything that is no video, with the view it is about.
    Message(Option<ViewKey>, Message),
    Frame(Shown),
}

/// A frame as the decoder would get it, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub key: ViewKey,
    pub number: u32,
    pub keyframe: bool,
    /// It builds on no frame but one that was confirmed. Not said on the stream.
    pub recovery: bool,
    /// Read from the frame; `None` with the real encoder.
    pub mark: Option<Mark>,
    /// The newest configuration's.
    pub size: (u32, u32),
    pub parameter_sets: Vec<Vec<u8>>,
    pub data: Vec<u8>,
}

/// The size and the parameter sets of a `Message::VideoConfig`.
type Configuration = ((u32, u32), Vec<Vec<u8>>);

/// What the receiving threads need to know of the views that are wanted.
#[derive(Default)]
struct Wanted {
    assemblers: BTreeMap<ViewKey, Assembler>,
    configurations: BTreeMap<ViewKey, Configuration>,
}

struct Shared {
    epoch: Instant,
    got: Sender<Got>,
    writer: Mutex<Writer>,
    wanted: Mutex<Wanted>,
    frames: Mutex<ViewFrames>,
    views: bool,
    /// The messages are left where they are, so that the path fills up.
    stalled: AtomicBool,
}

pub struct Viewer {
    shared: Arc<Shared>,
    pub handle: Handle,
    got: Receiver<Got>,
    /// Everything so far.
    pub log: Vec<Got>,
}

impl Viewer {
    /// `mode` is the one the host sends video in.
    pub fn new(connection: Connection, mode: VideoMode) -> Viewer {
        let views = connection.has_views();
        let Connection { mut reader, writer, datagrams, frames, mut bulk_reader, handle, .. } = connection;
        let (tell, got) = mpsc::channel();
        let mut wanted = Wanted::default();
        if !views {
            wanted.assemblers.insert(SOLE, Assembler::new(Timing::default()));
        }
        let shared = Arc::new(Shared {
            epoch: Instant::now(),
            got: tell,
            writer: Mutex::new(writer),
            wanted: Mutex::new(wanted),
            frames: Mutex::new(ViewFrames::new(Timing::default())),
            views,
            stalled: AtomicBool::new(false),
        });
        let messages = shared.clone();
        std::thread::spawn(move || {
            while let Ok(message) = read_message(&mut reader) {
                messages.take(message);
                while messages.stalled.load(SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let clipboard = shared.got.clone();
        std::thread::spawn(move || {
            while let Ok(message) = read_message(&mut bulk_reader) {
                let _ = clipboard.send(Got::Message(None, message));
            }
        });
        let video = shared.clone();
        match mode {
            VideoMode::Stream => {}
            VideoMode::Datagrams => _ = std::thread::spawn(move || video.assemble(datagrams)),
            VideoMode::FrameStreams if views => _ = std::thread::spawn(move || video.views(frames.receive())),
            VideoMode::FrameStreams => _ = std::thread::spawn(move || video.one(frames.receive())),
        }
        Viewer { shared, handle, got, log: Vec::new() }
    }

    /// From now on, or no longer, nothing is read off the ordered stream.
    pub fn stall(&self, stalled: bool) {
        self.shared.stalled.store(stalled, SeqCst);
    }

    pub fn send(&self, message: Message) {
        write_message(&mut *self.shared.writer.lock().unwrap(), &message).unwrap();
    }

    pub fn start(&self, start: StartView) {
        self.shared.frames.lock().unwrap().start(start.key);
        self.shared.wanted.lock().unwrap().assemblers.insert(start.key, Assembler::new(Timing::default()));
        self.send(Message::StartView(start));
    }

    /// Takes nothing more of the view in from now on.
    pub fn stop(&self, key: ViewKey) {
        self.shared.frames.lock().unwrap().stop(key);
        self.shared.wanted.lock().unwrap().assemblers.remove(&key);
        self.send(Message::StopView(key));
    }

    /// Waits for the next thing that is picked, and returns what is made of it.
    pub fn next<T>(&mut self, what: &str, mut pick: impl FnMut(&Got) -> Option<T>) -> T {
        let deadline = Instant::now() + SOON;
        loop {
            match self.got.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(got) => {
                    let picked = pick(&got);
                    self.log.push(got);
                    if let Some(picked) = picked {
                        return picked;
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!("{what} did not come; the last was {:?}", self.last_few()),
                Err(RecvTimeoutError::Disconnected) => panic!("{what} did not come before the end"),
            }
        }
    }

    fn last_few(&self) -> Vec<String> {
        let message = |got: &Got| matches!(got, Got::Message(_, message) if !matches!(message, Message::State { .. }));
        let few: Vec<String> =
            self.log.iter().filter(|got| message(got)).rev().take(6).map(|got| format!("{got:?}")).collect();
        few
    }

    pub fn message<T>(&mut self, what: &str, mut pick: impl FnMut(Option<ViewKey>, &Message) -> Option<T>) -> T {
        self.next(what, |got| match got {
            Got::Message(key, message) => pick(*key, message),
            Got::Frame(_) => None,
        })
    }

    /// The next frame of this view.
    pub fn frame(&mut self, key: ViewKey) -> Shown {
        self.next(&format!("a frame of {key}"), |got| match got {
            Got::Frame(shown) if shown.key == key => Some(shown.clone()),
            _ => None,
        })
    }

    pub fn frames(&mut self, key: ViewKey, count: usize) -> Vec<Shown> {
        (0..count).map(|_| self.frame(key)).collect()
    }

    /// Takes in whatever has come by the end of this time.
    pub fn watch(&mut self, time: Duration) {
        let deadline = Instant::now() + time;
        while let Ok(got) = self.got.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            self.log.push(got);
        }
    }

    /// Every frame of this view so far.
    pub fn shown(&self, key: ViewKey) -> Vec<&Shown> {
        let shown = self.log.iter().filter_map(|got| match got {
            Got::Frame(shown) if shown.key == key => Some(shown),
            _ => None,
        });
        shown.collect()
    }
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn send(&self, key: ViewKey, message: Message) {
        let message = if self.views { message.in_view(key) } else { message };
        let _ = write_message(&mut *self.writer.lock().unwrap(), &message);
    }

    fn take(&self, message: Message) {
        let (key, message) = match message {
            Message::View { key, message } => (Some(key), *message),
            message => (None, message),
        };
        match message {
            config @ Message::VideoConfig { .. } => self.configure(key.unwrap_or(SOLE), config),
            Message::VideoFrame { number, keyframe, data, .. } => {
                let key = key.unwrap_or(SOLE);
                self.show(key, number, if keyframe { FrameKind::Key } else { FrameKind::Delta }, data);
            }
            message => _ = self.got.send(Got::Message(key, message)),
        }
    }

    fn configure(&self, key: ViewKey, config: Message) {
        let Message::VideoConfig { width, height, parameter_sets, .. } = config else { panic!("{config:?}") };
        self.wanted.lock().unwrap().configurations.insert(key, ((width, height), parameter_sets));
    }

    fn show(&self, key: ViewKey, number: u32, kind: FrameKind, data: Vec<u8>) {
        let (keyframe, recovery) = (kind == FrameKind::Key, kind == FrameKind::Recovery);
        let wanted = self.wanted.lock().unwrap();
        let (size, sets) = wanted.configurations.get(&key).cloned().unwrap_or_default();
        let parameter_sets = if keyframe { sets } else { Vec::new() };
        let mark = read(&data).map(|(mark, _)| mark);
        let _ = self.got.send(Got::Frame(Shown { key, number, keyframe, recovery, mark, size, parameter_sets, data }));
    }

    fn decode(&self, key: ViewKey, frame: Frame) {
        let keyframe = frame.info.kind == FrameKind::Key;
        let data = if keyframe {
            let (config, unit) = split_key_body(&frame.body).unwrap();
            let unit = unit.to_vec();
            self.configure(key, config);
            unit
        } else {
            frame.body
        };
        self.show(key, frame.info.number, frame.info.kind, data);
        if frame.info.confirm {
            self.send(key, Message::Confirm { frame: frame.info.number });
        }
    }

    fn assemble(&self, datagrams: Datagrams) {
        while let Ok(received) = datagrams.receive(POLL) {
            let now = self.now_ms();
            if let Some(datagram) = received {
                let (key, rest) =
                    if self.views { ViewKey::split_prefix(&datagram).unwrap() } else { (SOLE, &datagram[..]) };
                if let Some(assembler) = self.wanted.lock().unwrap().assemblers.get_mut(&key) {
                    assembler.on_fragment(now, &parse(rest).unwrap());
                }
            }
            let events: Vec<(ViewKey, Vec<Event>)> = {
                let mut wanted = self.wanted.lock().unwrap();
                wanted.assemblers.iter_mut().map(|(key, assembler)| (*key, assembler.poll(now))).collect()
            };
            for (key, event) in events.into_iter().flat_map(|(key, events)| events.into_iter().map(move |e| (key, e))) {
                match event {
                    Event::Frame(frame) => self.decode(key, frame),
                    Event::Resend { frame, fragments } => self.send(key, Message::Resend { frame, fragments }),
                    Event::Recover { from } => self.send(key, Message::Recover { from }),
                }
            }
        }
    }

    fn views(&self, receiver: FrameReceiver) {
        while let Ok(event) = receiver.next(POLL) {
            let steps = {
                let (now, mut frames) = (self.now_ms(), self.frames.lock().unwrap());
                match event {
                    Some(FrameEvent::Opened { stream }) => frames.on_stream(stream),
                    Some(FrameEvent::Data { stream, bytes }) => frames.on_data(now, stream, &bytes),
                    Some(FrameEvent::End { stream }) => frames.on_end(stream),
                    Some(FrameEvent::Reset { stream }) => frames.on_reset(stream),
                    None => {}
                }
                frames.poll(now)
            };
            for step in steps {
                match step {
                    ViewStep::Frame(key, frame) => self.decode(key, frame),
                    ViewStep::Recover { key, from } => self.send(key, Message::Recover { from }),
                    ViewStep::Stop { stream } => receiver.stop(stream),
                }
            }
        }
    }

    fn one(&self, receiver: FrameReceiver) {
        let mut frames = Sequencer::new(Timing::default());
        while let Ok(event) = receiver.next(POLL) {
            let now = self.now_ms();
            match event {
                Some(FrameEvent::Opened { stream }) => frames.on_stream(now, stream),
                Some(FrameEvent::Data { stream, bytes }) => frames.on_data(now, stream, &bytes),
                Some(FrameEvent::End { stream }) => frames.on_end(stream),
                Some(FrameEvent::Reset { stream }) => frames.on_reset(stream),
                None => {}
            }
            for step in frames.poll(now) {
                match step {
                    Step::Frame(frame) => self.decode(SOLE, frame),
                    Step::Recover { from } => self.send(SOLE, Message::Recover { from }),
                    Step::Stop { stream } => receiver.stop(stream),
                }
            }
        }
    }
}
