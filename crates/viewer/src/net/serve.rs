//! One connection from its start to its end, and the threads that serve it.

use super::figures::Figures;
use super::live::Live;
use super::outbox::{Outbox, Way};
use super::{Link, Ui};
use macremote_transport::{Connection, Writer};
use std::io::Write;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

/// How a connection was when it ended. Both are false once the user has left:
/// that took everything down before.
pub(super) struct Ended {
    /// The user had paused it.
    pub on_a_break: bool,
    /// Remote windows were open.
    pub with_windows: bool,
}

impl Link {
    /// Runs the threads of one connection until it ends.
    pub(super) fn serve(&self, connection: Connection, generation: u64, ui: &dyn Ui, epoch: Instant) -> Ended {
        let has_views = connection.has_views();
        let Connection { reader, writer, datagrams, frames, bulk_reader, bulk_writer, handle } = connection;
        let (messages, outgoing) = mpsc::channel();
        self.video_elsewhere.store(false, Relaxed);
        *self.handle.lock().unwrap() = Some(handle);
        self.begin_session(Way::new(messages, bulk_writer), has_views);
        if !has_views {
            self.send(&self.desktop.ceiling().message());
        }
        if !self.target.holds(generation) {
            // Disconnect or another host, just before there was a handle to
            // hang up with.
            self.hang_up();
        }
        let ended = std::thread::scope(|scope| {
            if has_views {
                scope.spawn(|| self.read_view_datagrams(datagrams, epoch));
                scope.spawn(|| self.read_view_frames(frames.receive(), epoch));
            } else {
                scope.spawn(|| self.read_datagrams(datagrams, epoch));
                scope.spawn(|| self.read_frames(frames.receive(), epoch));
            }
            scope.spawn(|| self.read_host_clipboard(bulk_reader));
            scope.spawn(|| write_all(writer, outgoing));
            self.read_stream(reader, ui, epoch);
            // The scope waits for these threads: the writer ends with the
            // last way to it, the others with the connection.
            self.clipboard_disconnected();
            let on_a_break = self.standby_disconnected();
            let with_windows = self.views_disconnected();
            self.close();
            Ended { on_a_break, with_windows }
        });
        self.desktop.decoding.close();
        *self.desktop.figures.lock().unwrap() = Figures::default();
        *self.live.lock().unwrap() = Live::default();
        ended
    }

    /// From here on messages go to the host that `way` leads to.
    pub(super) fn begin_session(&self, way: Way, has_views: bool) {
        let outbox = Outbox::new(way.clone());
        self.standby_connected(way.clone());
        *self.outbox.lock().unwrap() = Some(outbox.clone());
        self.views_connected(way, &outbox, has_views);
    }
}

/// The connection's writer thread: a write may wait for the path, and here it
/// holds nobody else up.
fn write_all(mut writer: Writer, outgoing: Receiver<Vec<u8>>) {
    for bytes in outgoing {
        if writer.write_all(&bytes).is_err() {
            return;
        }
    }
}
