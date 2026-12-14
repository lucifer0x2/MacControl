//! Unreliable datagrams next to the stream: encrypted and paced like the
//! rest, but a lost one is not sent again and none waits for another.

use bytes::Bytes;
use quinn::{ConnectionError, SendDatagramError};
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;

#[derive(Clone)]
pub struct Datagrams {
    runtime: Arc<Runtime>,
    connection: quinn::Connection,
}

impl Datagrams {
    pub(crate) fn new(runtime: Arc<Runtime>, connection: quinn::Connection) -> Datagrams {
        Datagrams { runtime, connection }
    }

    /// The largest datagram the path takes right now. It can grow while the
    /// connection finds out what the path carries.
    pub fn max_len(&self) -> usize {
        self.connection.max_datagram_size().unwrap_or(0)
    }

    /// Queues one datagram. Blocks while the send buffer is full, that is,
    /// while the path is behind. A datagram too large for the path is
    /// dropped, like one lost on the way.
    pub fn send(&self, datagram: Vec<u8>) -> io::Result<()> {
        match self.runtime.block_on(self.connection.send_datagram_wait(Bytes::from(datagram))) {
            Ok(()) | Err(SendDatagramError::TooLarge) => Ok(()),
            Err(SendDatagramError::ConnectionLost(error)) => Err(error.into()),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    /// Waits up to `timeout` for a datagram. `Ok(None)` when none came;
    /// an error once the connection has ended.
    pub fn receive(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let waiting = async { tokio::time::timeout(timeout, self.connection.read_datagram()).await };
        match self.runtime.block_on(waiting) {
            Ok(Ok(datagram)) => Ok(Some(datagram.into())),
            Ok(Err(ConnectionError::ApplicationClosed(_) | ConnectionError::LocallyClosed)) => {
                Err(io::ErrorKind::UnexpectedEof.into())
            }
            Ok(Err(error)) => Err(error.into()),
            Err(_) => Ok(None),
        }
    }
}
