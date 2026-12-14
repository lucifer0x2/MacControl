//! Creating, configuring and closing the VideoToolbox compression session.

use crate::cf::{self, Dict};
use crate::log;
use objc2_core_foundation::{CFBoolean, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{kCMTimeInvalid, kCMVideoCodecType_HEVC};
use objc2_video_toolbox::{
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_EnableLTR, kVTCompressionPropertyKey_ExpectedFrameRate,
    kVTCompressionPropertyKey_MaxKeyFrameInterval, kVTCompressionPropertyKey_ProfileLevel,
    kVTCompressionPropertyKey_RealTime, kVTProfileLevel_HEVC_Main_AutoLevel,
    kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
    kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder, VTCompressionSession, VTSessionSetProperty,
};
use std::ptr::{null_mut, NonNull};

/// Not in the SDK headers, but listed by the encoder as a supported value.
const PROFILE_MAIN_444: &str = "HEVC_Main444_AutoLevel";
/// No periodic keyframes: they come only at start, on a size change, on request.
const KEYFRAME_INTERVAL: i32 = 1_000_000;

pub struct Session {
    pub vt: CFRetained<VTCompressionSession>,
    pub size: (u32, u32),
}
// SAFETY: VideoToolbox sessions may be used from any thread; all use here is
// serialised by `Encoder::state`.
unsafe impl Send for Session {}

pub fn close(session: Option<Session>) {
    if let Some(session) = session {
        // SAFETY: valid session; after this no output handler runs any more.
        unsafe {
            session.vt.complete_frames(kCMTimeInvalid);
            session.vt.invalidate();
        }
    }
}

pub fn set(session: &VTCompressionSession, key: &CFString, value: &CFType) {
    // SAFETY: valid session, key and value.
    let status = unsafe { VTSessionSetProperty(session, key, Some(value)) };
    if status != 0 {
        log::warn(&format!("encoder property {key} rejected: {status}"));
    }
}

pub fn create_session(
    size: (u32, u32),
    bitrate: u32,
    fps: u32,
    chroma_444: bool,
) -> Result<CFRetained<VTCompressionSession>, i32> {
    let yes: &CFType = CFBoolean::new(true).as_ref();
    let no: &CFType = CFBoolean::new(false).as_ref();
    let spec = Dict::empty();
    let mut out: *mut VTCompressionSession = null_mut();
    // SAFETY: valid keys; `out` receives a +1 reference on success.
    unsafe {
        spec.set(kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder, yes);
        spec.set(kVTVideoEncoderSpecification_EnableLowLatencyRateControl, yes);
        let status = VTCompressionSession::create(
            None,
            size.0 as i32,
            size.1 as i32,
            kCMVideoCodecType_HEVC,
            Some(cf::untyped(&spec)),
            None,
            None,
            None,
            null_mut(),
            NonNull::from(&mut out),
        );
        let Some(session) = NonNull::new(out).filter(|_| status == 0) else { return Err(status) };
        let session = CFRetained::from_raw(session);
        set(&session, kVTCompressionPropertyKey_RealTime, yes);
        set(&session, kVTCompressionPropertyKey_AllowFrameReordering, no);
        // Long-term references: what a frame lost on the way is recovered from
        // without a keyframe. Only accepted with low-latency rate control.
        set(&session, kVTCompressionPropertyKey_EnableLTR, yes);
        set(&session, kVTCompressionPropertyKey_MaxKeyFrameInterval, &CFNumber::new_i32(KEYFRAME_INTERVAL));
        set(&session, kVTCompressionPropertyKey_ExpectedFrameRate, &CFNumber::new_i32(fps as i32));
        set(&session, kVTCompressionPropertyKey_AverageBitRate, &CFNumber::new_i32(bitrate as i32));
        if chroma_444 {
            set(&session, kVTCompressionPropertyKey_ProfileLevel, &CFString::from_static_str(PROFILE_MAIN_444));
        } else {
            set(&session, kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_HEVC_Main_AutoLevel);
        }
        session.prepare_to_encode_frames();
        Ok(session)
    }
}
