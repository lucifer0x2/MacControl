//! One connection from its start to its end, and the threads that serve it.

use super::live::Live;
use super::outbox::{Outbox, Way};
use super::{Link, Ui};
use macremote_proto::Message;
use macremote_transport::{Connection, Writer};
use std::io::Write;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

impl Link {
    /// Runs the threads of one connection until it ends. Returns whether the
    /// user had paused it by then.
    pub(super) fn serve(&self, connection: Connection, generation: u64, ui: &dyn Ui, epoch: Instant) -> bool {
        let Connection { reader, writer, datagrams, frames, bulk_reader, bulk_writer, handle } = connection;
        let (messages, outgoing) = mpsc::channel();
        let way = Way::new(messages, bulk_writer);
        let outbox = Outbox::new(way.clone());
        self.standby_connected(way);
        self.decoding.open(&outbox);
        *self.outbox.lock().unwrap() = Some(outbox);
        *self.handle.lock().unwrap() = Some(handle);
        if !self.target.holds(generation) {
            // Disconnect or another host, just before there was a handle to
            // hang up with.
            self.hang_up();
        }
        self.video_elsewhere.store(false, Relaxed);
        let (cap, view_width, view_height) = *self.max_resolution.lock().unwrap();
        self.send(&Message::MaxResolution { cap, view_width, view_height });
        let on_a_break = std::thread::scope(|scope| {
            scope.spawn(|| self.read_datagrams(datagrams, epoch));
            scope.spawn(|| self.read_frames(frames.receive(), epoch));
            scope.spawn(|| self.read_host_clipboard(bulk_reader));
            scope.spawn(|| write_all(writer, outgoing));
            self.read_stream(reader, ui, epoch);
            // The scope waits for these threads: the writer ends with the
            // last way to it, the others with the connection.
            self.clipboard_disconnected();
            let on_a_break = self.standby_disconnected();
            self.close();
            on_a_break
        });
        self.decoding.close();
        *self.live.lock().unwrap() = Live::default();
        on_a_break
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
