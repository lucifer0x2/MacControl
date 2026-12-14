//! Reads an encoded frame out of the sample buffer VideoToolbox hands back.

use super::EncodedFrame;
use crate::cf;
use objc2_core_foundation::{CFDictionary, CFString};
use objc2_core_media::{
    kCMSampleAttachmentKey_NotSync, CMSampleBuffer, CMVideoFormatDescriptionGetHEVCParameterSetAtIndex,
};
use objc2_video_toolbox::kVTSampleAttachmentKey_RequireLTRAcknowledgementToken;
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};

/// Set on a frame that was made from a confirmed long-term reference. The
/// encoder attaches it; the SDK headers have no constant for it.
const REFERENCE_WAS_REFRESHED: &str = "ReferenceWasRefreshed";

pub(super) fn read_frame(sample: &CMSampleBuffer, size: (u32, u32), capture_us: u64) -> Option<EncodedFrame> {
    // SAFETY: the attachment dictionary and block buffer belong to `sample`,
    // which outlives this function; NotSync and ReferenceWasRefreshed map to
    // booleans, the token to a number.
    unsafe {
        let (mut keyframe, mut refreshed, mut ltr_token) = (true, false, None);
        if let Some(attachments) = sample.sample_attachments_array(false) {
            if attachments.count() > 0 {
                let info = &*(attachments.value_at_index(0) as *const CFDictionary);
                keyframe = !cf::get_bool(info, kCMSampleAttachmentKey_NotSync).unwrap_or(false);
                let refreshed_key = CFString::from_static_str(REFERENCE_WAS_REFRESHED);
                refreshed = cf::get_bool(info, &*refreshed_key).unwrap_or(false);
                ltr_token = cf::get_i64(info, kVTSampleAttachmentKey_RequireLTRAcknowledgementToken);
            }
        }
        let block = sample.data_buffer()?;
        let mut data = vec![0u8; block.data_length()];
        if data.is_empty() || block.copy_data_bytes(0, data.len(), NonNull::new(data.as_mut_ptr() as *mut c_void)?) != 0
        {
            return None;
        }
        let parameter_sets = if keyframe { parameter_sets(sample) } else { Vec::new() };
        Some(EncodedFrame {
            width: size.0,
            height: size.1,
            capture_us,
            keyframe,
            refreshed: refreshed && !keyframe,
            ltr_token,
            parameter_sets,
            data,
        })
    }
}

fn parameter_sets(sample: &CMSampleBuffer) -> Vec<Vec<u8>> {
    let mut sets = Vec::new();
    // SAFETY: the returned pointers stay valid while the format description lives.
    unsafe {
        let Some(format) = sample.format_description() else { return sets };
        let mut count = 1usize;
        let mut index = 0usize;
        while index < count {
            let (mut bytes, mut len) = (std::ptr::null::<u8>(), 0usize);
            let status = CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
                &format,
                index,
                &mut bytes,
                &mut len,
                &mut count,
                null_mut(),
            );
            if status != 0 || bytes.is_null() {
                break;
            }
            sets.push(std::slice::from_raw_parts(bytes, len).to_vec());
            index += 1;
        }
    }
    sets
}
