//! The decoder thread: feeds the video sink in the order the receiving
//! threads hand frames over, and tells the host what became of them.

use super::Link;
use crate::display::{FrameSink, ShowError};
use macremote_proto::Message;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const KEYFRAME_REQUEST_GAP: Duration = Duration::from_millis(500);

/// Work for the decoder thread.
pub(super) enum Decode {
    Config {
        width: u32,
        height: u32,
        parameter_sets: Vec<Vec<u8>>,
    },
    Frame {
        capture_us: u64,
        keyframe: bool,
        data: Vec<u8>,
        /// The frame's number, when the host wants to hear that it was decoded.
        confirm: Option<u32>,
    },
}

impl Link {
    /// Without a `sink` the video is received and measured but not shown.
    pub(super) fn decode_forever(&self, mut sink: Option<Box<dyn FrameSink>>, work: Receiver<Decode>) {
        let mut last_request: Option<Instant> = None;
        for item in work {
            let failed = match (item, sink.as_mut()) {
                (Decode::Config { width, height, parameter_sets }, sink) => {
                    let configured = sink.is_none_or(|sink| sink.configure(&parameter_sets).is_ok());
                    if configured {
                        self.live.lock().unwrap().size = Some((width, height));
                    }
                    !configured
                }
                (Decode::Frame { capture_us, keyframe, data, confirm }, sink) => {
                    match sink.map_or(Ok(()), |sink| sink.show(&data, capture_us)) {
                        Ok(()) => {
                            self.live.lock().unwrap().decoded += 1;
                            // Only now may the host build a recovery frame on this one.
                            if let Some(frame) = confirm {
                                self.send(&Message::Confirm { frame });
                            }
                            false
                        }
                        // A frame from before the first configuration; the host
                        // sends a configuration with every keyframe.
                        Err(ShowError::NoFormat) => !keyframe,
                        Err(error) => {
                            eprintln!("frame captured at {capture_us} us could not be decoded: {error:?}");
                            self.live.lock().unwrap().undecodable += 1;
                            true
                        }
                    }
                }
            };
            if failed && last_request.is_none_or(|t| t.elapsed() >= KEYFRAME_REQUEST_GAP) {
                last_request = Some(Instant::now());
                self.send(&Message::RequestKeyframe);
            }
        }
    }
}
