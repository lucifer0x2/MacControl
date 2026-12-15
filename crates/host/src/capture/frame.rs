//! What ScreenCaptureKit attaches to a picture.

use crate::cf;
use crate::stage::{Content, Points};
use objc2_core_foundation::{CFDictionary, CFNumber, CGRect};
use objc2_core_graphics::CGRectMakeWithDictionaryRepresentation;
use objc2_core_media::CMSampleBuffer;
use objc2_screen_capture_kit::{
    SCFrameStatus, SCStreamFrameInfoContentRect, SCStreamFrameInfoContentScale, SCStreamFrameInfoScaleFactor,
    SCStreamFrameInfoStatus,
};

pub fn status(sample: &CMSampleBuffer) -> Option<SCFrameStatus> {
    // SAFETY: SCStreamFrameInfoStatus maps to a number.
    read(sample, |info| unsafe { cf::get_i64(info, SCStreamFrameInfoStatus).map(|v| SCFrameStatus(v as isize)) })
}

/// Where the window is in the picture; `None` when that is not said.
pub fn content(sample: &CMSampleBuffer) -> Option<Content> {
    // SAFETY: the rectangle is stored as a dictionary and both scales as numbers.
    read(sample, |info| unsafe {
        let number = |key| (info.value(cf::key_ptr(key)) as *const CFNumber).as_ref()?.as_f64();
        let stored = info.value(cf::key_ptr(SCStreamFrameInfoContentRect)) as *const CFDictionary;
        let mut rect = CGRect::default();
        if !CGRectMakeWithDictionaryRepresentation(stored.as_ref(), &mut rect) {
            return None;
        }
        Some(Content {
            size: Points { width: rect.size.width, height: rect.size.height },
            scale: number(SCStreamFrameInfoContentScale)?,
            pixels_per_point: number(SCStreamFrameInfoScaleFactor)?,
        })
    })
}

fn read<T>(sample: &CMSampleBuffer, what: impl FnOnce(&CFDictionary) -> Option<T>) -> Option<T> {
    // SAFETY: the attachments array holds one dictionary per sample, which
    // lives as long as the array.
    unsafe {
        let attachments = sample.sample_attachments_array(false)?;
        if attachments.count() == 0 {
            return None;
        }
        what(&*(attachments.value_at_index(0) as *const CFDictionary))
    }
}
