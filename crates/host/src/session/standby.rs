//! A pause in a session: the connection stays, the rest stands still until the
//! viewer comes back or is gone.

use super::io::Threads;
use super::outgoing::{Outgoing, Queue};
use crate::{lock, log};
use macremote_proto::Message;
use macremote_transport::PathReport;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often the lock state is looked at meanwhile.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// What the reader thread passes on to the session's loop. It has dealt with
/// the input and the clipboard by then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Pause {
        lock_screen: bool,
        /// For `Message::Paused`.
        clipboard_sent: u32,
    },
    Resume,
}

/// Tells the viewer that all stands still, and waits until it resumes. Returns
/// whether it did: otherwise the connection is over. Meanwhile the viewer hears
/// only when the screen is locked or unlocked.
pub fn hold(paused: Message, queue: &Queue, threads: &Threads, locked: &mut bool) -> bool {
    let (since, before) = (Instant::now(), threads.handle().report());
    log::info(&format!("{paused:?}"));
    queue.push(Outgoing::Message(paused.encode()));
    let resumed = wait(LOOK_EVERY, &threads.asks, || {
        if lock::changed(locked) {
            queue.push(Outgoing::Message(Message::State { locked: *locked, bitrate_bps: 0 }.encode()));
        }
    });
    log::info(&summary(resumed, since.elapsed(), before, threads.handle().report()));
    resumed
}

/// What the pause cost the path.
fn summary(resumed: bool, lasted: Duration, before: PathReport, after: PathReport) -> String {
    format!(
        "{} after {:.1} s of standby | {} packets and {} bytes sent, {} bytes received meanwhile",
        if resumed { "resumed" } else { "the connection ended" },
        lasted.as_secs_f64(),
        after.sent_packets - before.sent_packets,
        after.sent_bytes - before.sent_bytes,
        after.received_bytes - before.received_bytes,
    )
}

/// Returns whether `Ask::Resume` came before the reader thread ended. `look`
/// runs every `pause` until then.
fn wait(pause: Duration, asks: &Receiver<Ask>, mut look: impl FnMut()) -> bool {
    loop {
        match asks.recv_timeout(pause) {
            Ok(Ask::Resume) => return true,
            Ok(Ask::Pause { .. }) => {} // it is paused already
            Err(RecvTimeoutError::Timeout) => look(),
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const SHORT: Duration = Duration::from_millis(2);

    #[test]
    fn it_lasts_until_the_viewer_resumes() {
        let (reader, asks) = mpsc::channel();
        let mut looks = 0;
        let resumed = wait(SHORT, &asks, || {
            looks += 1;
            if looks == 3 {
                reader.send(Ask::Pause { lock_screen: false, clipboard_sent: 0 }).unwrap();
            }
            if looks == 5 {
                reader.send(Ask::Resume).unwrap();
            }
        });
        assert!(resumed);
        assert_eq!(looks, 5);
    }

    #[test]
    fn it_ends_with_the_connection() {
        let (reader, asks) = mpsc::channel::<Ask>();
        drop(reader);
        assert!(!wait(SHORT, &asks, || panic!("there is nothing to wait for")));
    }
}
