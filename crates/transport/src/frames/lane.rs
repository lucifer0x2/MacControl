//! Frames of one picture, each on a stream of its own, next to those of other
//! pictures on the same connection.
//!
//! How lanes share the path: the streams of focused lanes go first, then those
//! of the others, and among equals the frame that was sent first. Strictly so:
//! while focused frames fill the path, the others wait. What a lane has handed
//! to the transport counts towards the one send window, whatever its priority,
//! so a lane without the focus also hands over nothing while a focused one is
//! in the middle of a frame; only what it handed over before that is ahead in
//! the window, and it still leaves after the focused frame.

use super::FrameReceiver;
use quinn::{SendStream, VarInt, WriteError};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use tokio::runtime::Runtime;
use tokio::sync::watch;

/// Error code of a stream its sender abandoned.
const ABANDONED: u32 = 1;
/// Frames told apart by their priority; after these it starts over.
const TURNS: u64 = 1 << 30;

/// How one `send` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// All of it was handed to the transport, which delivers it unless it is
    /// abandoned or stopped later.
    Whole,
    /// It was abandoned, or the receiver stopped it, before all was handed over.
    Abandoned,
}

/// What the lanes of a connection have in common.
pub(super) struct Shared {
    runtime: Arc<Runtime>,
    connection: quinn::Connection,
    /// Counts the frames of all lanes, which gives them one order.
    turns: AtomicU64,
    /// How many focused frames are being handed over.
    focused_sends: watch::Sender<usize>,
}

impl Shared {
    pub fn new(runtime: Arc<Runtime>, connection: quinn::Connection) -> Shared {
        Shared { runtime, connection, turns: AtomicU64::new(0), focused_sends: watch::channel(0).0 }
    }

    pub fn receive(&self) -> FrameReceiver {
        FrameReceiver::start(&self.runtime, self.connection.clone())
    }
}

/// Counts as a focused frame being handed over for as long as it exists.
struct Ahead<'a>(&'a watch::Sender<usize>);

impl<'a> Ahead<'a> {
    fn new(sends: &'a watch::Sender<usize>) -> Ahead<'a> {
        sends.send_modify(|sends| *sends += 1);
        Ahead(sends)
    }
}

impl Drop for Ahead<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|sends| *sends -= 1);
    }
}

/// What applies to all streams of a lane, also to those already sent.
#[derive(Clone, Copy)]
struct Orders {
    /// Streams with an order below this are abandoned.
    abandoned_below: u64,
    focused: bool,
}

/// One picture's frames, from its start to its stop. Clones are the same lane.
#[derive(Clone)]
pub struct FrameLane {
    shared: Arc<Shared>,
    orders: Arc<watch::Sender<Orders>>,
}

impl FrameLane {
    pub(super) fn new(shared: Arc<Shared>, focused: bool) -> FrameLane {
        FrameLane { shared, orders: Arc::new(watch::channel(Orders { abandoned_below: 0, focused }).0) }
    }

    /// Sends `parts`, one after the other, on a stream of their own. `order`
    /// rises from one call to the next within the lane; the lower one is
    /// served first. Blocks while the send window is full, that is, while the
    /// path is behind, and returns early when the stream is abandoned or
    /// stopped. Lanes block each other only as the module says, provided that
    /// each sends from a thread of its own.
    pub fn send(&self, order: u64, parts: &[&[u8]]) -> io::Result<Sent> {
        let turn = self.shared.turns.fetch_add(1, Relaxed);
        let mut orders = self.orders.subscribe();
        self.shared.runtime.block_on(async {
            let mut stream = tokio::select! {
                biased;
                _ = orders.wait_for(|orders| order < orders.abandoned_below) => return Ok(Sent::Abandoned),
                opened = self.shared.connection.open_uni() => opened?,
            };
            // Dropping a stream finishes it, which would deliver the part
            // that was written as if it were all; so reset it instead.
            match self.write(&mut stream, &mut orders, order, turn, parts).await {
                Ok(Sent::Abandoned) => {
                    let _ = stream.reset(VarInt::from_u32(ABANDONED));
                    Ok(Sent::Abandoned)
                }
                Err(WriteError::Stopped(code)) => {
                    let _ = stream.reset(code);
                    Ok(Sent::Abandoned)
                }
                Err(error) => Err(error.into()),
                Ok(Sent::Whole) => {
                    let _ = stream.finish();
                    tokio::spawn(watch_over(stream, orders, order, turn));
                    Ok(Sent::Whole)
                }
            }
        })
    }

    async fn write(
        &self,
        stream: &mut SendStream,
        orders: &mut watch::Receiver<Orders>,
        order: u64,
        turn: u64,
        parts: &[&[u8]],
    ) -> Result<Sent, WriteError> {
        let mut others = self.shared.focused_sends.subscribe();
        let (mut served_as, mut _ahead) = (None, None);
        for part in parts {
            let mut rest = *part;
            while !rest.is_empty() {
                let Orders { abandoned_below, focused } = *orders.borrow_and_update();
                if order < abandoned_below {
                    return Ok(Sent::Abandoned);
                }
                if served_as.replace(focused) != Some(focused) {
                    let _ = stream.set_priority(priority(focused, turn));
                    _ahead = focused.then(|| Ahead::new(&self.shared.focused_sends));
                }
                let written = async {
                    if !focused {
                        // The sender is in `shared`, so this ends only well.
                        let _ = others.wait_for(|sends| *sends == 0).await;
                    }
                    stream.write(rest).await
                };
                tokio::select! {
                    biased;
                    _ = orders.changed() => {}
                    written = written => rest = &rest[written?..],
                }
            }
        }
        Ok(Sent::Whole)
    }

    /// Stops sending every stream of this lane whose order is below this one:
    /// what is lost of them is not sent again, and a `send` that waits on one
    /// returns. Other lanes do not notice.
    pub fn abandon_below(&self, order: u64) {
        self.orders.send_if_modified(|orders| {
            let rises = order > orders.abandoned_below;
            orders.abandoned_below = orders.abandoned_below.max(order);
            rises
        });
    }

    /// Abandons everything, also what is sent on this lane from now on.
    pub fn close(&self) {
        self.abandon_below(u64::MAX);
    }

    /// Whether this lane's frames go before those of lanes without the focus,
    /// the ones on their way included. A new lane does not have it.
    pub fn set_focused(&self, focused: bool) {
        self.orders.send_if_modified(|orders| std::mem::replace(&mut orders.focused, focused) != focused);
    }
}

/// Keeps a stream that was written in full until all of it is acknowledged.
/// A stream the receiver stops is not reset by QUIC itself: without this,
/// its lost packets would be sent again until they arrive.
async fn watch_over(mut stream: SendStream, mut orders: watch::Receiver<Orders>, order: u64, turn: u64) {
    let mut stopped = std::pin::pin!(stream.stopped());
    let mut lane_is_there = true;
    loop {
        let Orders { abandoned_below, focused } = *orders.borrow_and_update();
        if order < abandoned_below {
            let _ = stream.reset(VarInt::from_u32(ABANDONED));
            return;
        }
        let _ = stream.set_priority(priority(focused, turn));
        tokio::select! {
            outcome = &mut stopped => {
                if let Ok(Some(code)) = outcome {
                    let _ = stream.reset(code);
                }
                return;
            }
            changed = orders.changed(), if lane_is_there => lane_is_there = changed.is_ok(),
        }
    }
}

/// Below the two-way stream's priority of 0, so that its small messages never
/// wait behind video, and above the bulk data's. Focused frames are in the
/// upper half of what is between, the others in the lower one, and in both it
/// falls from one frame to the next.
fn priority(focused: bool, turn: u64) -> i32 {
    let first = if focused { -1 } else { -1 - TURNS as i32 };
    (first - (turn % TURNS) as i32).max(i32::MIN + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_frames_go_first_and_focused_ones_before_all_others() {
        assert!(priority(true, 0) < 0, "behind the two-way stream");
        assert!(priority(true, 0) > priority(true, 1));
        assert!(priority(false, 0) > priority(false, 1));
        assert!(priority(true, TURNS - 1) > priority(false, 0), "the last focused one before the first other");
        assert!(priority(false, TURNS - 1) > i32::MIN, "before the bulk data");
        assert_eq!(priority(true, TURNS), priority(true, 0));
    }
}
