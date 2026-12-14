//! The options passed with one frame: what it is forced to be, and which
//! long-term references the viewer has confirmed since the last frame.

use super::request::Force;
use crate::cf::{self, Dict};
use objc2_core_foundation::{CFBoolean, CFRetained, CFType};
use objc2_video_toolbox::{
    kVTEncodeFrameOptionKey_AcknowledgedLTRTokens, kVTEncodeFrameOptionKey_ForceKeyFrame,
    kVTEncodeFrameOptionKey_ForceLTRRefresh,
};

/// `None` when the frame needs no options.
pub fn frame_options(force: Force, acknowledged: &[i64]) -> Option<CFRetained<Dict>> {
    if force == Force::Nothing && acknowledged.is_empty() {
        return None;
    }
    let options = Dict::empty();
    let yes: &CFType = CFBoolean::new(true).as_ref();
    // SAFETY: valid keys with values of the types VideoToolbox documents.
    unsafe {
        match force {
            Force::Keyframe => options.set(kVTEncodeFrameOptionKey_ForceKeyFrame, yes),
            Force::Recovery => options.set(kVTEncodeFrameOptionKey_ForceLTRRefresh, yes),
            Force::Nothing => {}
        }
        if !acknowledged.is_empty() {
            let tokens = cf::number_array(acknowledged);
            options.set(kVTEncodeFrameOptionKey_AcknowledgedLTRTokens, tokens.as_ref());
        }
    }
    Some(options)
}
