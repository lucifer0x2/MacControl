//! What the session sends, and the threads that send it: messages on the
//! stream, video frames cut into datagrams or on a stream each.

use super::monitor::Counts;
use super::newest::Newest;
use super::video::VideoMode;
use crate::sendq::SendQueue;
use macremote_proto::video::{self, FrameInfo, SentFrames, StreamHeader};
use macremote_proto::{Message, StopReason, ViewKey};
use macremote_transport::{Datagrams, FrameLane, Sent, Writer};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub enum Outgoing {
    /// An encoded message for the stream.
    Message(Vec<u8>),
    /// The same for one that may have been said anew meanwhile.
    Newest(Arc<Newest>),
    /// The same for the last word about a view: what has been counted of it when
    /// this leaves is all there is.
    Last { of: Arc<Counts>, key: ViewKey, reason: StopReason },
    /// The same for a message that is part of the video of a view.
    VideoMessage { of: Arc<Shipping>, frame: bool, bytes: Vec<u8> },
    /// A video frame for the datagrams or for a stream of its own. `token`
    /// is what the encoder wants back once the viewer has confirmed the frame.
    Frame { of: Arc<Shipping>, info: FrameInfo, token: Option<i64>, body: Vec<u8> },
    /// Datagrams the viewer asked for again; these go on the urgent lane.
    Fragments { of: Arc<Shipping>, fragments: Vec<Vec<u8>> },
}

impl Outgoing {
    /// The picture this is part of; `None` for a message.
    pub fn video_of(&self) -> Option<&Arc<Shipping>> {
        match self {
            Outgoing::Message(_) | Outgoing::Newest(_) | Outgoing::Last { .. } => None,
            Outgoing::VideoMessage { of, .. } | Outgoing::Frame { of, .. } | Outgoing::Fragments { of, .. } => Some(of),
        }
    }
}

pub type Queue = SendQueue<Outgoing>;

/// What the sending threads have to know about the picture a frame belongs to:
/// one for every start of a view.
pub struct Shipping {
    /// In front of every frame; `None` in a session with one picture.
    pub key: Option<ViewKey>,
    pub lane: FrameLane,
    pub sent: Mutex<SentFrames>,
    /// Frames the encoder produced that were not sent, or not to their end,
    /// because the viewer had given up what they build on.
    pub unsent: AtomicU64,
    pub counts: Arc<Counts>,
    epoch: Instant,
    closed: AtomicBool,
    /// Fragments that wait to be sent again.
    again: AtomicUsize,
}

/// So many fragments of a view may wait to be sent again, some megabytes. The
/// viewer asks once more for what it still misses.
const MOST_AGAIN: usize = 4_096;

impl Shipping {
    pub fn new(key: Option<ViewKey>, lane: FrameLane, counts: Arc<Counts>, epoch: Instant) -> Shipping {
        let (sent, unsent, closed) = (Mutex::default(), AtomicU64::new(0), AtomicBool::new(false));
        Shipping { key, lane, sent, unsent, counts, epoch, closed, again: AtomicUsize::new(0) }
    }

    /// Whether so many more fragments may be queued again, and notes them.
    /// Always, in a session with one picture.
    pub fn may_repeat(&self, fragments: usize) -> bool {
        let waiting = self.again.fetch_add(fragments, SeqCst);
        let may = self.key.is_none() || waiting == 0 || waiting + fragments <= MOST_AGAIN;
        if !may {
            self.again.fetch_sub(fragments, SeqCst);
        }
        may
    }

    /// Nothing more of this leaves, also not the rest of a frame that is just
    /// being sent, nor what the viewer still asks for.
    pub fn close(&self) {
        let mut sent = self.sent.lock().unwrap();
        self.closed.store(true, SeqCst);
        *sent = SentFrames::default();
        self.lane.close();
    }

    fn is_closed(&self) -> bool {
        self.closed.load(SeqCst)
    }

    /// Notes a frame for `Resend` and `Confirm`. Returns whether it may go out.
    fn remember(&self, info: FrameInfo, token: Option<i64>, fragments: Arc<Vec<Vec<u8>>>) -> bool {
        let mut sent = self.sent.lock().unwrap();
        let open = !self.is_closed();
        if open {
            sent.insert(self.epoch.elapsed().as_millis() as u64, info, token, fragments);
        }
        open
    }
}

/// The ways for video that are not the ordered stream.
#[derive(Clone)]
pub struct Ways {
    pub datagrams: Datagrams,
    pub mode: VideoMode,
}

impl Ways {
    /// Sends what is no message. Returns false once the connection is over.
    fn ship(&self, item: Outgoing, queue: &Queue) -> bool {
        match item {
            Outgoing::Frame { of, info, token, body } if self.mode == VideoMode::FrameStreams => {
                ship_on_a_stream(&of, info, token, &body)
            }
            Outgoing::Frame { of, info, token, body } => self.ship_in_datagrams(&of, info, token, &body, queue),
            Outgoing::Fragments { of, fragments } => self.ship_again(&of, fragments),
            Outgoing::Message(_) | Outgoing::Newest(_) | Outgoing::Last { .. } | Outgoing::VideoMessage { .. } => true,
        }
    }

    fn ship_in_datagrams(
        &self,
        of: &Shipping,
        info: FrameInfo,
        token: Option<i64>,
        body: &[u8],
        queue: &Queue,
    ) -> bool {
        let most = self.datagrams.max_len();
        let fragments = Arc::new(match of.key {
            Some(key) => video::split_in_view(key, &info, body, most),
            None => video::split(&info, body, most),
        });
        if !of.remember(info, token, fragments.clone()) {
            return true;
        }
        for (index, fragment) in fragments.iter().enumerate() {
            // What the viewer waits for goes before what it has not missed yet.
            while let Some(urgent) = queue.take_urgent() {
                if let Outgoing::Fragments { of, fragments } = urgent {
                    if !self.ship_again(&of, fragments) {
                        return false;
                    }
                }
            }
            if of.is_closed() {
                return true;
            }
            if self.datagrams.send(fragment.clone()).is_err() {
                return false;
            }
            of.sent.lock().unwrap().progress(info.number, index + 1);
            of.counts.submitted_bytes(fragment.len());
        }
        of.counts.submitted_frame();
        true
    }

    fn ship_again(&self, of: &Shipping, fragments: Vec<Vec<u8>>) -> bool {
        of.again.fetch_sub(fragments.len(), SeqCst);
        fragments.into_iter().take_while(|_| !of.is_closed()).all(|fragment| {
            of.counts.submitted_bytes(fragment.len());
            self.datagrams.send(fragment).is_ok()
        })
    }
}

fn ship_on_a_stream(of: &Shipping, info: FrameInfo, token: Option<i64>, body: &[u8]) -> bool {
    // Nothing is kept to send again: the transport does that.
    if !of.remember(info, token, Arc::default()) {
        return true;
    }
    let prefix = of.key.map(ViewKey::prefix);
    let prefix = prefix.as_ref().map_or(&[][..], |prefix| &prefix[..]);
    let header = StreamHeader { info, body_len: body.len() as u32 }.encode();
    match of.lane.send(info.number as u64, &[prefix, &header, body]) {
        Ok(Sent::Whole) => {
            of.counts.submitted_bytes(prefix.len() + header.len() + body.len());
            of.counts.submitted_frame();
            true
        }
        Ok(Sent::Abandoned) => {
            of.unsent.fetch_add(1, Relaxed);
            true
        }
        Err(_) => false,
    }
}

/// The writer thread: messages, and the video where no view has a thread of its
/// own for it.
///
/// A send returns once the transport has taken the bytes, and it takes only
/// little ahead of what the path carries. So an item that is still being
/// written is one the path has not carried yet, and the queue's backlog age
/// shows it.
pub fn write_loop(mut writer: Writer, ways: &Ways, queue: &Queue) {
    while let Some(item) = queue.pop() {
        let delivered = match item {
            Outgoing::Message(bytes) => writer.write_all(&bytes).is_ok(),
            Outgoing::Last { of, key, reason } => {
                of.stopped(key.generation, reason);
                writer.write_all(&Message::ViewStopped { key, reason }.encode()).is_ok()
            }
            Outgoing::Newest(newest) => newest.take().is_none_or(|bytes| writer.write_all(&bytes).is_ok()),
            Outgoing::VideoMessage { of, frame, bytes } => {
                let delivered = writer.write_all(&bytes).is_ok();
                of.counts.submitted_bytes(bytes.len());
                if frame {
                    of.counts.submitted_frame();
                }
                delivered
            }
            item => ways.ship(item, queue),
        };
        if !delivered {
            break;
        }
        queue.sent();
    }
}

/// The thread of one view that sends each frame on a stream of its own. Only
/// with a thread each does a view without the focus make way for the one that
/// has it, see `FrameLane`.
pub fn ship_loop(ways: &Ways, queue: &Queue) {
    while let Some(item) = queue.pop() {
        if !ways.ship(item, queue) {
            break;
        }
        queue.sent();
    }
    queue.close();
}
