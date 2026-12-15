//! An established connection, for callers that use threads instead of async:
//! a blocking reader, a blocking writer, datagrams, a stream per frame, a way
//! for large data nobody waits for, and a handle for statistics and close.

use crate::bulk::{self, BulkReader, BulkWriter};
use crate::datagram::Datagrams;
use crate::frames::FrameStreams;
use quinn::{ConnectionError, Endpoint, ReadError, RecvStream, SendStream, VarInt};
use std::io::{self, Read, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;

/// How long `close` waits for the closing packet to leave.
const CLOSE_FLUSH: Duration = Duration::from_millis(200);

pub struct Connection {
    pub reader: Reader,
    pub writer: Writer,
    pub datagrams: Datagrams,
    pub frames: FrameStreams,
    pub bulk_reader: BulkReader,
    pub bulk_writer: BulkWriter,
    pub handle: Handle,
}

impl Connection {
    pub(crate) fn new(
        runtime: Arc<Runtime>,
        endpoint: Endpoint,
        connection: quinn::Connection,
        send: SendStream,
        recv: RecvStream,
        pacing_bps: Arc<AtomicU64>,
    ) -> Connection {
        let (bulk_reader, bulk_writer) = bulk::ends(&runtime, &connection);
        Connection {
            reader: Reader { runtime: runtime.clone(), recv },
            writer: Writer { runtime: runtime.clone(), send },
            datagrams: Datagrams::new(runtime.clone(), connection.clone()),
            frames: FrameStreams::new(runtime.clone(), connection.clone()),
            bulk_reader,
            bulk_writer,
            handle: Handle { runtime, endpoint, connection, pacing_bps, views: false },
        }
    }

    pub(crate) fn with_views(mut self, views: bool) -> Connection {
        self.handle.views = views;
        self
    }

    /// `Handle::has_views`.
    pub fn has_views(&self) -> bool {
        self.handle.has_views()
    }
}

/// The receiving half of the stream. `read` blocks; it returns 0 once the
/// other side has closed the connection.
pub struct Reader {
    runtime: Arc<Runtime>,
    recv: RecvStream,
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.runtime.block_on(self.recv.read(buf)) {
            Ok(Some(len)) => Ok(len),
            Ok(None) => Ok(0),
            Err(ReadError::ConnectionLost(ConnectionError::ApplicationClosed(_) | ConnectionError::LocallyClosed)) => {
                Ok(0)
            }
            Err(error) => Err(error.into()),
        }
    }
}

/// The sending half of the stream. `write` blocks while the send window is
/// full, that is, while the path is behind.
pub struct Writer {
    runtime: Arc<Runtime>,
    send: SendStream,
}

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.runtime.block_on(self.send.write(buf)).map_err(io::Error::from)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What QUIC knows about the path right now.
#[derive(Debug, Clone, Copy, Default)]
pub struct PathReport {
    pub rtt: Duration,
    /// The rate packets are spaced at; below its ceiling after heavy loss.
    pub pacing_bps: u64,
    pub sent_packets: u64,
    pub lost_packets: u64,
    pub congestion_events: u64,
    pub sent_bytes: u64,
    pub received_bytes: u64,
    pub mtu: u16,
}

#[derive(Clone)]
pub struct Handle {
    runtime: Arc<Runtime>,
    endpoint: Endpoint,
    connection: quinn::Connection,
    pacing_bps: Arc<AtomicU64>,
    views: bool,
}

impl Handle {
    pub fn peer(&self) -> SocketAddr {
        self.connection.remote_address()
    }

    /// Both sides offered views while signalling, so this session has them,
    /// from its first message to its last. Both sides see the same here.
    pub fn has_views(&self) -> bool {
        self.views
    }

    #[cfg(test)]
    pub(crate) fn local_port(&self) -> u16 {
        self.endpoint.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    pub fn report(&self) -> PathReport {
        let stats = self.connection.stats();
        PathReport {
            rtt: stats.path.rtt,
            pacing_bps: self.pacing_bps.load(Relaxed),
            sent_packets: stats.path.sent_packets,
            lost_packets: stats.path.lost_packets,
            congestion_events: stats.path.congestion_events,
            sent_bytes: stats.udp_tx.bytes,
            received_bytes: stats.udp_rx.bytes,
            mtu: stats.path.current_mtu,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.connection.close_reason().is_some()
    }

    /// Ends the connection; blocked readers and writers on both ends return.
    /// Does not wait: the closing packet leaves on the transport's own threads,
    /// so `close` has to follow before the last of the connection is dropped.
    pub fn hang_up(&self) {
        self.connection.close(VarInt::from_u32(0), b"");
        self.endpoint.close(VarInt::from_u32(0), b"");
    }

    /// `hang_up`, and waits up to `CLOSE_FLUSH` for the closing packet to leave.
    pub fn close(&self) {
        self.hang_up();
        let _ = self.runtime.block_on(async { tokio::time::timeout(CLOSE_FLUSH, self.endpoint.wait_idle()).await });
    }
}
