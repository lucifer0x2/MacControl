//! Large data nobody waits for (the clipboard), next to the two-way stream.
//!
//! On the two-way stream it would hold up all that is written after it, input
//! and video included. Here it goes in parts, each on a stream of its own that
//! is served after every other stream. A part is sent once the one before it
//! was acknowledged: the send window is shared by all streams, so more than a
//! little of this in it would block the others' writes whatever their priority.
//!
//! The parts use two-way streams of which one way is not used, because the
//! one-way streams are the video's and their order means something there.

use quinn::{Connection, ConnectionError, ReadError, RecvStream};
use std::io::{self, Read, Write};
use std::sync::Arc;
use tokio::runtime::Runtime;

/// An eighth of the default send window. What the pacer has of a part goes out
/// before input written after it: 26 ms of it on a path of 10 Mbps.
const PART_BYTES: usize = 32 * 1024;
/// Streams for parts that either side may have open at once. One is in use at
/// a time; the others bridge the time until the end of earlier ones is known.
pub(crate) const STREAMS: u32 = 4;
/// Below the two-way stream and every video frame.
const PRIORITY: i32 = i32::MIN;

/// The sending end. `write` blocks until the other side has what it reports as
/// written, which is at most one part.
pub struct BulkWriter {
    runtime: Arc<Runtime>,
    connection: Connection,
}

/// The receiving end: the bytes in the order they were written. `read` blocks;
/// it returns 0 once the connection is closed.
pub struct BulkReader {
    runtime: Arc<Runtime>,
    connection: Connection,
    part: Option<RecvStream>,
}

pub(crate) fn ends(runtime: &Arc<Runtime>, connection: &Connection) -> (BulkReader, BulkWriter) {
    let (runtime, connection) = (runtime.clone(), connection.clone());
    let writer = BulkWriter { runtime: runtime.clone(), connection: connection.clone() };
    (BulkReader { runtime, connection, part: None }, writer)
}

impl Write for BulkWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let part = &buf[..buf.len().min(PART_BYTES)];
        if part.is_empty() {
            return Ok(0);
        }
        self.runtime.block_on(async {
            let (mut stream, _unused) = self.connection.open_bi().await?;
            let _ = stream.set_priority(PRIORITY);
            stream.write_all(part).await?;
            let _ = stream.finish();
            match stream.stopped().await? {
                None => Ok(part.len()),
                Some(_) => Err(io::Error::other("the other side does not take this")),
            }
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for BulkReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.runtime.block_on(async {
            loop {
                let part = match &mut self.part {
                    Some(part) => part,
                    None => match self.connection.accept_bi().await {
                        Ok((_unused, part)) => self.part.insert(part),
                        Err(error) => return ended(error),
                    },
                };
                match part.read(buf).await {
                    Ok(Some(len)) => return Ok(len),
                    Ok(None) => self.part = None,
                    Err(ReadError::ConnectionLost(error)) => return ended(error),
                    Err(error) => return Err(error.into()),
                }
            }
        })
    }
}

/// A connection either side closed is the end of the data, not a failure.
fn ended(error: ConnectionError) -> io::Result<usize> {
    match error {
        ConnectionError::ApplicationClosed(_) | ConnectionError::LocallyClosed => Ok(0),
        error => Err(error.into()),
    }
}
