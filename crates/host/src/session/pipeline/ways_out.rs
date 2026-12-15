//! Where a picture's frames go from the encoder, and how long they wait there.

use super::super::context::Context;
use super::super::outgoing::{ship_loop, Queue};
use super::super::owed::Owed;
use super::super::video::Video;
use crate::log;
use crate::stage::{EncodedFrame, EncodedSink};
use macremote_proto::ViewKey;
use std::sync::Arc;
use std::thread::JoinHandle;

/// Where the encoder's frames go.
pub fn output(video: &Arc<Video>, owed: Option<Arc<Owed>>) -> EncodedSink {
    let sink = video.sink();
    let Some(owed) = owed else { return sink };
    Arc::new(move |frame: EncodedFrame| {
        owed.came_out(frame.capture_us);
        sink(frame);
    })
}

pub fn backlog(queue: &Queue, key: Option<ViewKey>) -> u32 {
    key.map_or_else(|| queue.backlog_ms(), |key| queue.backlog_ms_of(key.view))
}

/// A queue with a thread that sends what is in it.
pub fn own_thread(context: &Context) -> (Arc<Queue>, Option<JoinHandle<()>>) {
    let queue = Arc::new(Queue::default());
    let (ways, frames) = (context.ways.clone(), queue.clone());
    match std::thread::Builder::new().name("frames".into()).spawn(move || ship_loop(&ways, &frames)) {
        Ok(thread) => (queue, Some(thread)),
        Err(error) => {
            log::warn(&format!("no thread for the frames of a view: {error}"));
            (context.queue.clone(), None)
        }
    }
}
