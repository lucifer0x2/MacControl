//! The receiving end of the per-frame streams: one task takes in the streams
//! the other side opens, one task per stream reads it, and a thread of the
//! caller's picks up what they find.

use quinn::{ReadError, RecvStream};
use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::task::AbortHandle;

/// What happened on the incoming streams. `stream` counts them in the order
/// the sender opened them, from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameEvent {
    /// The stream exists. Reported for every stream, in order, as soon as
    /// anything of it or of a later stream has arrived, and before its data.
    Opened { stream: u64 },
    /// The stream's next bytes, in order.
    Data { stream: u64, bytes: Vec<u8> },
    /// The stream ended after the last byte the sender wrote.
    End { stream: u64 },
    /// The sender abandoned the stream; no more of it will come.
    Reset { stream: u64 },
}

type Readers = Arc<Mutex<HashMap<u64, AbortHandle>>>;

pub struct FrameReceiver {
    events: Receiver<FrameEvent>,
    readers: Readers,
}

impl FrameReceiver {
    pub(super) fn start(runtime: &Runtime, connection: quinn::Connection) -> FrameReceiver {
        let (found, events) = mpsc::channel();
        let readers = Readers::default();
        let reading = readers.clone();
        runtime.spawn(async move {
            // Ends with the connection; the readers end with it as well, and
            // with the last of them the channel closes.
            while let Ok(stream) = connection.accept_uni().await {
                let index = stream.id().index();
                if found.send(FrameEvent::Opened { stream: index }).is_err() {
                    return;
                }
                // Under the lock, so that the reader cannot be done, and
                // take itself off the list, before it is on it.
                let mut list = reading.lock().unwrap();
                let reader = tokio::spawn(read(stream, index, found.clone(), reading.clone()));
                list.insert(index, reader.abort_handle());
            }
        });
        FrameReceiver { events, readers }
    }

    /// Waits up to `timeout` for the next event. `Ok(None)` when none came;
    /// an error once the connection has ended and all events were taken.
    pub fn next(&self, timeout: Duration) -> io::Result<Option<FrameEvent>> {
        match self.events.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(io::ErrorKind::UnexpectedEof.into()),
        }
    }

    /// Stops receiving a stream and tells the sender to stop sending it.
    /// Events of it that were found before may still come.
    pub fn stop(&self, stream: u64) {
        if let Some(reader) = self.readers.lock().unwrap().remove(&stream) {
            // Dropping a stream that was not read to its end stops it.
            reader.abort();
        }
    }
}

async fn read(mut stream: RecvStream, index: u64, found: Sender<FrameEvent>, readers: Readers) {
    loop {
        let event = match stream.read_chunk(usize::MAX, true).await {
            Ok(Some(chunk)) => FrameEvent::Data { stream: index, bytes: chunk.bytes.into() },
            Ok(None) => FrameEvent::End { stream: index },
            Err(ReadError::Reset(_)) => FrameEvent::Reset { stream: index },
            Err(_) => break, // the connection is gone
        };
        let last = !matches!(event, FrameEvent::Data { .. });
        if found.send(event).is_err() || last {
            break;
        }
    }
    readers.lock().unwrap().remove(&index);
}
