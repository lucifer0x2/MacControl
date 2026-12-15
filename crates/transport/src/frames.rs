//! One stream per unit of data (a video frame), next to the two-way stream.
//!
//! QUIC repairs what is lost inside each stream, and a stream that waits for
//! a repair does not hold back the streams after it. The sender can abandon
//! a stream and the receiver can stop one; what was lost of it is then not
//! sent again and its share of the send window is free at once.
//!
//! Frames of pictures that have nothing to do with each other travel in
//! lanes (see `FrameLane`): abandoning those of one leaves the others alone.
//!
//! Two things the calling code relies on, read in `quinn-proto` 0.11.19:
//! - The send window counts what was written and not acknowledged over all
//!   streams of the connection (`StreamsState::write_limit`), so `send`
//!   blocks while the path is behind, as a write on the one stream does.
//! - Streams are served in the order of their priority, and streams of the
//!   same priority take turns packet by packet. Every stream here gets a
//!   priority of its own, older first, so an older frame's bytes, repairs
//!   included, go out before a newer frame's.

mod lane;
mod receive;

pub use lane::{FrameLane, Sent};
pub use receive::{FrameEvent, FrameReceiver};

use lane::Shared;
use std::io;
use std::sync::Arc;
use tokio::runtime::Runtime;

/// The streams of one connection, for either end. With a single picture on
/// the connection its own `send` and `abandon_below` are all it takes; with
/// several, each gets a lane.
#[derive(Clone)]
pub struct FrameStreams {
    shared: Arc<Shared>,
    only: FrameLane,
}

impl FrameStreams {
    pub(crate) fn new(runtime: Arc<Runtime>, connection: quinn::Connection) -> FrameStreams {
        let shared = Arc::new(Shared::new(runtime, connection));
        FrameStreams { only: FrameLane::new(shared.clone(), true), shared }
    }

    /// A new lane, for one picture from its start to its stop. The receiver
    /// cannot tell lanes apart: what is sent has to say whose it is.
    pub fn lane(&self) -> FrameLane {
        FrameLane::new(self.shared.clone(), false)
    }

    /// `FrameLane::send` on the lane for a connection with a single picture.
    pub fn send(&self, order: u64, parts: &[&[u8]]) -> io::Result<Sent> {
        self.only.send(order, parts)
    }

    /// `FrameLane::abandon_below` for the frames of `send`.
    pub fn abandon_below(&self, order: u64) {
        self.only.abandon_below(order);
    }

    /// Starts taking in the streams the other side opens, of all its lanes.
    /// Call once.
    pub fn receive(&self) -> FrameReceiver {
        self.shared.receive()
    }
}
