//! What the viewer says about one picture, as far as it is about the video.
//! The reader thread leaves most of it for the session's loop. The reports
//! about lost video it acts on itself: every millisecond until a lost frame is
//! repaired is a millisecond the picture stands still.

use super::video::Video;
use crate::stage::Encode;
use macremote_proto::{Feedback, MaxRes, Message};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

/// Where the frames come from that the viewer speaks about.
type Source = (Arc<Video>, Arc<dyn Encode>);

#[derive(Default)]
pub struct Remote {
    pub feedback: Mutex<Option<Feedback>>,
    /// `(setting, viewer video height in pixels)`.
    pub max_resolution: Mutex<Option<(MaxRes, u32)>>,
    pub keyframe_wanted: AtomicBool,
    /// While there is video to speak about.
    video: Mutex<Option<Source>>,
}

impl Remote {
    pub fn attach(&self, video: Arc<Video>, encoder: Arc<dyn Encode>) {
        *self.video.lock().unwrap() = Some((video, encoder));
    }

    pub fn detach(&self) {
        *self.video.lock().unwrap() = None;
    }

    /// Acts on `message`, or gives it back if it is about something else.
    pub fn take(&self, message: Message) -> Option<Message> {
        match message {
            Message::MaxResolution { cap, view_height, .. } => {
                *self.max_resolution.lock().unwrap() = Some((cap, view_height as u32));
            }
            Message::RequestKeyframe => self.keyframe_wanted.store(true, SeqCst),
            Message::Feedback(_) | Message::Resend { .. } | Message::Confirm { .. } | Message::Recover { .. } => {
                if let Some((video, encoder)) = self.video.lock().unwrap().as_ref() {
                    self.about_frames(message, video, encoder.as_ref());
                }
            }
            other => return Some(other),
        }
        None
    }

    fn about_frames(&self, message: Message, video: &Video, encoder: &dyn Encode) {
        match message {
            Message::Feedback(feedback) => {
                video.counters.lost.fetch_add(feedback.lost as u64, Relaxed);
                video.counters.repaired.fetch_add(feedback.repaired as u64, Relaxed);
                *self.feedback.lock().unwrap() = Some(feedback);
            }
            Message::Resend { frame, fragments } => video.resend(frame, &fragments),
            Message::Confirm { frame } => {
                if let Some(token) = video.confirmed(frame) {
                    encoder.acknowledge(token);
                }
            }
            Message::Recover { from } if video.needs_recovery(from) => encoder.request_recovery(),
            _ => {}
        }
    }
}
