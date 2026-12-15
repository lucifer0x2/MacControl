//! The connection threads of a session and the state they share with it.

use super::ask::Ask;
use super::clipboard::SharedClipboard;
use super::coming::Coming;
use super::context::Context;
use super::outgoing::{write_loop, Queue};
use super::reader::{read_loop, Pictures};
use super::typing::Typing;
use super::user_side::UserSide;
use macremote_transport::{BulkReader, BulkWriter, Handle, Reader, Writer};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;

/// What of a connection belongs to the threads alone.
pub struct Ends {
    pub reader: Reader,
    pub writer: Writer,
    pub bulk_reader: BulkReader,
    pub bulk_writer: BulkWriter,
    pub handle: Handle,
}

pub struct Threads {
    handle: Handle,
    pub typing: Arc<Typing>,
    pub clipboard: Arc<SharedClipboard>,
    closed: Arc<AtomicBool>,
    queue: Arc<Queue>,
    threads: Vec<JoinHandle<()>>,
}

impl Threads {
    /// `pictures` is who hears what the viewer says about the video, and
    /// `asks` leads to the session's loop.
    pub fn spawn(
        ends: Ends,
        context: &Arc<Context>,
        coming: Arc<Coming>,
        (typing, input): (Typing, JoinHandle<()>),
        pictures: impl FnOnce(&Arc<Typing>) -> Pictures,
        asks: Sender<Ask>,
    ) -> std::io::Result<Threads> {
        let Ends { reader, writer, bulk_reader, bulk_writer, handle } = ends;
        let (queue, closed) = (context.queue.clone(), Arc::new(AtomicBool::new(false)));
        let typing = Arc::new(typing);
        let board = context.stage.pasteboard();
        let clipboard = Arc::new(SharedClipboard::on(board, bulk_writer, coming.clone()));
        let texts = {
            let clipboard = clipboard.clone();
            std::thread::Builder::new().name("texts".into()).spawn(move || clipboard.take_from(bulk_reader))?
        };
        let reading = {
            let (queue, closed) = (queue.clone(), closed.clone());
            let pictures = pictures(&typing);
            let user_side = UserSide::new(typing.clone(), clipboard.clone(), asks.clone());
            std::thread::Builder::new().name("reader".into()).spawn(move || {
                read_loop(reader, user_side, pictures);
                coming.end();
                closed.store(true, SeqCst);
                queue.close();
                let _ = asks.send(Ask::End);
            })?
        };
        let writing = {
            let (context, closed) = (context.clone(), closed.clone());
            std::thread::Builder::new().name("writer".into()).spawn(move || {
                write_loop(writer, &context.ways, &context.queue);
                closed.store(true, SeqCst);
                context.queue.close();
            })?
        };
        Ok(Threads { handle, typing, clipboard, closed, queue, threads: vec![reading, writing, input, texts] })
    }

    /// For the path statistics in the session's log line.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn closed(&self) -> bool {
        self.closed.load(SeqCst)
    }

    /// Closes the connection and waits for its threads.
    pub fn finish(self) {
        self.queue.close();
        self.handle.close();
        // With them goes what the input thread waits for.
        drop((self.typing, self.clipboard));
        for thread in self.threads {
            let _ = thread.join();
        }
    }
}
