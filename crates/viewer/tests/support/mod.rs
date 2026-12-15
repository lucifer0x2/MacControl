//! Real HEVC for tests: pictures of four colours, encoded by this Mac.

use block2::RcBlock;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFMutableDictionary, CFRetained, CFString, CFType};
use objc2_core_media::{
    kCMSampleAttachmentKey_NotSync, kCMTimeInvalid, kCMVideoCodecType_HEVC, CMSampleBuffer, CMTime,
    CMVideoFormatDescriptionGetHEVCParameterSetAtIndex,
};
use objc2_core_video::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, CVPixelBuffer,
    CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_video_toolbox::{
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_RealTime, VTCompressionSession,
    VTEncodeInfoFlags, VTSessionSetProperty,
};
use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};
use std::sync::{Arc, Mutex};

pub struct Frame {
    /// Only for a key frame.
    pub parameter_sets: Vec<Vec<u8>>,
    pub data: Vec<u8>,
}

/// Encodes `count` pictures. Their quarters are red, green, blue and grey, from
/// the top left to the bottom right, and a black bar moves through them.
pub fn encode(width: usize, height: usize, count: usize) -> Vec<Frame> {
    let frames: Arc<Mutex<Vec<Frame>>> = Arc::default();
    let mut session: *mut VTCompressionSession = null_mut();
    // SAFETY: the out-pointer holds a +1 reference on success; every image and
    // block outlives the call it is passed to.
    unsafe {
        let (wide, high) = (width as i32, height as i32);
        let codec = kCMVideoCodecType_HEVC;
        let out = NonNull::from(&mut session);
        let status = VTCompressionSession::create(None, wide, high, codec, None, None, None, None, null_mut(), out);
        assert_eq!(status, 0, "compression session");
        let session = CFRetained::from_raw(NonNull::new(session).unwrap());
        let (yes, no): (&CFType, &CFType) = (CFBoolean::new(true).as_ref(), CFBoolean::new(false).as_ref());
        VTSessionSetProperty(&session, kVTCompressionPropertyKey_RealTime, Some(yes));
        VTSessionSetProperty(&session, kVTCompressionPropertyKey_AllowFrameReordering, Some(no));
        for time in 0..count {
            let sink = frames.clone();
            let output = RcBlock::new(move |status: i32, _: VTEncodeInfoFlags, sample: *mut CMSampleBuffer| {
                assert_eq!(status, 0, "encoding");
                sink.lock().unwrap().push(read(sample.as_ref().expect("a frame")));
            });
            let status = session.encode_frame_with_output_handler(
                &picture(width, height, time),
                CMTime::new(time as i64, 30),
                kCMTimeInvalid,
                None,
                null_mut(),
                RcBlock::as_ptr(&output),
            );
            assert_eq!(status, 0, "encoding");
        }
        session.complete_frames(kCMTimeInvalid);
        session.invalidate();
    }
    let frames = std::mem::take(&mut *frames.lock().unwrap());
    assert_eq!(frames.len(), count);
    assert!(frames[0].parameter_sets.len() >= 3, "the first is a key frame");
    frames
}

/// SAFETY: for samples as the encoder makes them.
unsafe fn read(sample: &CMSampleBuffer) -> Frame {
    let block = sample.data_buffer().expect("data");
    let mut data = vec![0u8; block.data_length()];
    let to = NonNull::new(data.as_mut_ptr() as *mut c_void).unwrap();
    assert_eq!(block.copy_data_bytes(0, data.len(), to), 0);
    let dependent = sample.sample_attachments_array(false).is_some_and(|attachments| {
        let first = &*(attachments.value_at_index(0) as *const CFDictionary);
        let value = first.value(kCMSampleAttachmentKey_NotSync as *const CFString as *const c_void);
        !value.is_null() && (*(value as *const CFBoolean)).as_bool()
    });
    let mut parameter_sets = Vec::new();
    let format = sample.format_description().expect("a format");
    let mut count = if dependent { 0 } else { 1 };
    while parameter_sets.len() < count {
        let (mut bytes, mut length) = (std::ptr::null(), 0);
        let index = parameter_sets.len();
        let status = CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(
            &format,
            index,
            &mut bytes,
            &mut length,
            &mut count,
            null_mut(),
        );
        assert_eq!(status, 0, "parameter set");
        parameter_sets.push(std::slice::from_raw_parts(bytes, length).to_vec());
    }
    Frame { parameter_sets, data }
}

fn picture(width: usize, height: usize, time: usize) -> CFRetained<CVPixelBuffer> {
    // Brightness, then the two colour differences.
    const QUARTERS: [[u8; 3]; 4] = [[63, 102, 240], [173, 42, 26], [32, 240, 118], [126, 128, 128]];
    let attributes = CFMutableDictionary::<CFString, CFType>::empty();
    let surface = CFMutableDictionary::<CFString, CFType>::empty();
    let mut out: *mut CVPixelBuffer = null_mut();
    // SAFETY: the out-pointer holds a +1 reference on success; the planes are
    // written inside the lock and within their rows.
    unsafe {
        attributes.set(kCVPixelBufferIOSurfacePropertiesKey, surface.as_ref());
        let attributes: &CFDictionary<CFString, CFType> = attributes.as_ref();
        let format = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
        let out = NonNull::from(&mut out);
        assert_eq!(CVPixelBufferCreate(None, width, height, format, Some(attributes.as_opaque()), out), 0);
        let buffer = CFRetained::from_raw(NonNull::new(*out.as_ptr()).unwrap());
        CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        let bar = (time * 16) % width;
        for plane in 0..2 {
            let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, plane) as *mut u8;
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, plane);
            for y in 0..height / (plane + 1) {
                let row = std::slice::from_raw_parts_mut(base.add(y * stride), width);
                for (x, value) in row.iter_mut().enumerate() {
                    let lower = y * (plane + 1) >= height / 2;
                    let colour = QUARTERS[2 * usize::from(lower) + usize::from(x >= width / 2)];
                    let black = (bar..bar + 16).contains(&x);
                    *value = match (plane, black) {
                        (0, true) => 16,
                        (0, false) => colour[0],
                        (_, true) => 128,
                        (_, false) => colour[1 + x % 2],
                    };
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        buffer
    }
}
