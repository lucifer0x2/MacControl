//! One stream per unit of data (a video frame), next to the two-way stream.
//!
//! QUIC repairs what is lost inside each stream, and a stream that waits for
//! a repair does not hold back the streams after it. The sender can abandon
//! a stream and the receiver can stop one; what was lost of it is then not
//! sent again and its share of the send window is free at once.
//!
//! Two things the calling code relies on, read in `quinn-proto` 0.11.19:
//! - The send window counts what was written and not acknowledged over all
//!   streams of the connection (`StreamsState::write_limit`), so `send`
//!   blocks while the path is behind, as a write on the one stream does.
//! - Streams are served in the order of their priority, and streams of the
//!   same priority take turns packet by packet. Every stream here gets a
//!   priority of its own, older first, so an older frame's bytes, repairs
//!   included, go out before a newer frame's.

mod receive;

pub use receive::{FrameEvent, FrameReceiver};

use quinn::{SendStream, VarInt, WriteError};
use std::io;
use std::sync::Arc;
use tokio::runtime::Runtime;
use tokio::sync::watch;

/// Error code of a stream its sender abandoned.
const ABANDONED: u32 = 1;

/// How one `send` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// All of it was handed to the transport, which delivers it unless it is
    /// abandoned or stopped later.
    Whole,
    /// It was abandoned, or the receiver stopped it, before all was handed over.
    Abandoned,
}

/// The streams of one connection, for either end.
#[derive(Clone)]
pub struct FrameStreams {
    runtime: Arc<Runtime>,
    connection: quinn::Connection,
    /// Streams with an order below this are abandoned.
    abandoned_below: Arc<watch::Sender<u64>>,
}

impl FrameStreams {
    pub(crate) fn new(runtime: Arc<Runtime>, connection: quinn::Connection) -> FrameStreams {
        FrameStreams { runtime, connection, abandoned_below: Arc::new(watch::channel(0).0) }
    }

    /// Sends `parts`, one after the other, on a stream of their own. `order`
    /// rises from one call to the next; the lower one is served first.
    /// Blocks while the send window is full, that is, while the path is
    /// behind, and returns early when the stream is abandoned or stopped.
    pub fn send(&self, order: u64, parts: &[&[u8]]) -> io::Result<Sent> {
        let abandoned = || wait_until_abandoned(self.abandoned_below.subscribe(), order);
        self.runtime.block_on(async {
            let mut stream = tokio::select! {
                biased;
                _ = abandoned() => return Ok(Sent::Abandoned),
                opened = self.connection.open_uni() => opened?,
            };
            let _ = stream.set_priority(priority(order));
            let written = tokio::select! {
                biased;
                _ = abandoned() => None,
                written = write_parts(&mut stream, parts) => Some(written),
            };
            // Dropping a stream finishes it, which would deliver the part
            // that was written as if it were all; so reset it instead.
            match written {
                None => {
                    let _ = stream.reset(VarInt::from_u32(ABANDONED));
                    Ok(Sent::Abandoned)
                }
                Some(Err(WriteError::Stopped(code))) => {
                    let _ = stream.reset(code);
                    Ok(Sent::Abandoned)
                }
                Some(Err(error)) => Err(error.into()),
                Some(Ok(())) => {
                    let _ = stream.finish();
                    tokio::spawn(watch_over(stream, wait_until_abandoned(self.abandoned_below.subscribe(), order)));
                    Ok(Sent::Whole)
                }
            }
        })
    }

    /// Stops sending every stream whose order is below this one: what is
    /// lost of them is not sent again, and a `send` that waits on one returns.
    pub fn abandon_below(&self, order: u64) {
        self.abandoned_below.send_if_modified(|below| {
            let rises = order > *below;
            *below = (*below).max(order);
            rises
        });
    }

    /// Starts taking in the streams the other side opens. Call once.
    pub fn receive(&self) -> FrameReceiver {
        FrameReceiver::start(&self.runtime, self.connection.clone())
    }
}

async fn write_parts(stream: &mut SendStream, parts: &[&[u8]]) -> Result<(), WriteError> {
    for part in parts {
        stream.write_all(part).await?;
    }
    Ok(())
}

/// Resolves once streams of this order are abandoned; never otherwise.
async fn wait_until_abandoned(mut below: watch::Receiver<u64>, order: u64) {
    if below.wait_for(|below| order < *below).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Keeps a stream that was written in full until all of it is acknowledged.
/// A stream the receiver stops is not reset by QUIC itself: without this,
/// its lost packets would be sent again until they arrive.
async fn watch_over(mut stream: SendStream, abandoned: impl std::future::Future<Output = ()>) {
    let stopped = stream.stopped();
    tokio::select! {
        outcome = stopped => {
            if let Ok(Some(code)) = outcome {
                let _ = stream.reset(code);
            }
        }
        _ = abandoned => {
            let _ = stream.reset(VarInt::from_u32(ABANDONED));
        }
    }
}

/// Below the two-way stream's priority of 0, so that its small messages
/// never wait behind video; falling as `order` rises.
fn priority(order: u64) -> i32 {
    (-1i32).wrapping_sub((order & 0x7FFF_FFFF) as i32)
}
