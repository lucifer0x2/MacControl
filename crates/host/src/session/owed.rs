//! The newest picture of a view until a frame of it has come out of the
//! encoder. A picture may find the path full, or the encoder may drop it to
//! keep to its bitrate. While things move the next one makes up for that; the
//! last one before the source stands still would be missing for good.

use crate::encoder::Picture;
use crate::stage::Encode;
use objc2_core_video::CVPixelBuffer;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;

/// An encoder that has not answered by then has dropped the picture.
const AGAIN_AFTER_US: u64 = 100_000;

struct Kept {
    picture: Picture,
    /// `None` while there was no room for it.
    handed_over_us: Option<u64>,
}

/// Shared by the capture, the encoder's output and the session's loop.
#[derive(Default)]
pub struct Owed {
    /// Held while a picture is handed over, so that none follows a newer one.
    kept: Mutex<Option<Kept>>,
    /// One above the capture time of the newest frame that came out.
    out_us: AtomicU64,
}

impl Owed {
    /// The capture has a new picture. Returns whether there was room for it.
    pub fn take(&self, image: &CVPixelBuffer, encoder: &dyn Encode, now_us: impl Fn() -> u64, room: bool) -> bool {
        let mut kept = self.kept.lock().unwrap();
        let handed_over_us = room.then(now_us);
        *kept = Some(Kept { picture: Picture(image.into()), handed_over_us });
        if let Some(now_us) = handed_over_us {
            encoder.encode(image, now_us);
        }
        room
    }

    /// Makes up for what is missing as soon as there is room; call it at every
    /// tick. Otherwise the encoder sees to what it was asked for.
    pub fn settle(&self, encoder: &dyn Encode, now_us: u64, room: bool) {
        let mut kept = self.kept.lock().unwrap();
        let out = self.out_us.load(SeqCst);
        if kept.as_ref().and_then(|kept| kept.handed_over_us).is_some_and(|at| out > at) {
            *kept = None;
        }
        let Some(kept) = kept.as_mut() else { return encoder.encode_again_if_requested(now_us) };
        let due = kept.handed_over_us.is_none_or(|at| now_us.saturating_sub(at) >= AGAIN_AFTER_US);
        if room && due {
            kept.handed_over_us = Some(now_us);
            encoder.encode(&kept.picture.0, now_us);
        }
    }

    /// A frame of a picture from this moment has come out. Called by the
    /// encoder, also in the middle of `take` and `settle`.
    pub fn came_out(&self, capture_us: u64) {
        self.out_us.fetch_max(capture_us + 1, SeqCst);
    }

    /// The picture is out of date, and another one is on its way.
    pub fn forget(&self) {
        *self.kept.lock().unwrap() = None;
    }
}

#[cfg(test)]
mod tests;
