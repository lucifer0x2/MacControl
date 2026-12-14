//! What the session sends, and the writer thread that sends it: messages on
//! the stream, video frames cut into datagrams or on a stream each.

use super::video::VideoMode;
use crate::sendq::SendQueue;
use macremote_proto::video::{self, FrameInfo, SentFrames, StreamHeader};
use macremote_transport::{Datagrams, FrameStreams, Sent, Writer};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub enum Outgoing {
    /// An encoded message for the stream.
    Message(Vec<u8>),
    /// The same for a message that is part of the video.
    VideoMessage(Vec<u8>),
    /// A video frame for the datagrams or for a stream of its own. `token`
    /// is what the encoder wants back once the viewer has confirmed the frame.
    Frame { info: FrameInfo, token: Option<i64>, body: Vec<u8> },
    /// Datagrams the viewer asked for again; these go on the urgent lane.
    Fragments(Vec<Vec<u8>>),
}

impl Outgoing {
    pub fn is_video(&self) -> bool {
        !matches!(self, Outgoing::Message(_))
    }
}

pub type Queue = SendQueue<Outgoing>;

/// The ways out of the session that the writer thread owns.
pub struct Lanes {
    pub writer: Writer,
    pub datagrams: Datagrams,
    pub frames: FrameStreams,
    pub mode: VideoMode,
}

/// What the writer shares with the rest of the session.
pub struct Shared<'a> {
    pub queue: &'a Queue,
    pub sent: &'a Mutex<SentFrames>,
    /// Frames that were abandoned while they were being written.
    pub cut_short: &'a AtomicU64,
    pub epoch: Instant,
}

/// A send returns once the transport has taken the bytes, and it takes only
/// little ahead of what the path carries. So an item that is still being
/// written is one the path has not carried yet, and the queue's backlog age
/// shows it.
pub fn write_loop(lanes: Lanes, shared: Shared<'_>) {
    let Lanes { mut writer, datagrams, frames, mode } = lanes;
    let Shared { queue, sent, cut_short, epoch } = shared;
    let send_all = |fragments: Vec<Vec<u8>>| fragments.into_iter().all(|fragment| datagrams.send(fragment).is_ok());
    while let Some(item) = queue.pop() {
        let delivered = match item {
            Outgoing::Message(bytes) | Outgoing::VideoMessage(bytes) => writer.write_all(&bytes).is_ok(),
            Outgoing::Fragments(fragments) => send_all(fragments),
            Outgoing::Frame { info, token, body } if mode == VideoMode::FrameStreams => {
                // Nothing is kept to send again: the transport does that.
                sent.lock().unwrap().insert(epoch.elapsed().as_millis() as u64, info, token, Arc::default());
                let header = StreamHeader { info, body_len: body.len() as u32 }.encode();
                let outcome = frames.send(info.number as u64, &[&header, &body]);
                if matches!(outcome, Ok(Sent::Abandoned)) {
                    cut_short.fetch_add(1, Relaxed);
                }
                outcome.is_ok()
            }
            Outgoing::Frame { info, token, body } => {
                let fragments = Arc::new(video::split(&info, &body, datagrams.max_len()));
                sent.lock().unwrap().insert(epoch.elapsed().as_millis() as u64, info, token, fragments.clone());
                fragments.iter().enumerate().all(|(index, fragment)| {
                    // What the viewer waits for goes before what it has not missed yet.
                    while let Some(urgent) = queue.take_urgent() {
                        if let Outgoing::Fragments(again) = urgent {
                            if !send_all(again) {
                                return false;
                            }
                        }
                    }
                    let delivered = datagrams.send(fragment.clone()).is_ok();
                    sent.lock().unwrap().progress(info.number, index + 1);
                    delivered
                })
            }
        };
        if !delivered {
            break;
        }
        queue.sent();
    }
}
