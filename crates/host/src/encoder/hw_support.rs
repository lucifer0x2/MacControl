//! Test-only helpers for the hardware tests: synthetic pictures and a
//! VideoToolbox decoder that reports what each frame decoded to.

use crate::cf::{self, Dict};
use block2::RcBlock;
use objc2_core_foundation::{CFNumber, CFRetained, CFType};
use objc2_core_media::{
    kCMBlockBufferAssureMemoryNowFlag, kCMTimeInvalid, CMBlockBuffer, CMFormatDescription, CMSampleBuffer,
    CMSampleTimingInfo, CMTime, CMVideoFormatDescriptionCreateFromHEVCParameterSets,
};
use objc2_core_video::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, CVImageBuffer, CVPixelBuffer, CVPixelBufferCreate,
    CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeightOfPlane,
    CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use objc2_video_toolbox::{VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionSession};
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::sync::{Arc, Mutex};

/// A picture that differs from its neighbours everywhere: diagonal bands that
/// move three steps per `time`, under a pattern of blocks that moves down.
pub fn picture(width: usize, height: usize, time: usize) -> CFRetained<CVPixelBuffer> {
    let attributes = Dict::empty();
    let surface: CFRetained<Dict> = Dict::empty();
    let mut out: *mut CVPixelBuffer = null_mut();
    // SAFETY: valid attributes; `out` receives a +1 reference on success; the
    // planes are written inside the lock and within their reported sizes.
    unsafe {
        attributes.set(kCVPixelBufferIOSurfacePropertiesKey, surface.as_ref());
        let status = CVPixelBufferCreate(
            None,
            width,
            height,
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            Some(cf::untyped(&attributes)),
            NonNull::from(&mut out),
        );
        assert_eq!(status, 0, "CVPixelBufferCreate");
        let buffer = CFRetained::from_raw(NonNull::new(out).expect("a pixel buffer"));
        CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        for plane in 0..2 {
            let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, plane) as *mut u8;
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, plane);
            let (columns, rows) =
                (CVPixelBufferGetWidthOfPlane(&buffer, plane), CVPixelBufferGetHeightOfPlane(&buffer, plane));
            for y in 0..rows {
                let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                for (x, value) in row.iter_mut().enumerate().take(columns * (plane + 1)) {
                    let blocks = ((x / 16) * 7 + (y / 16 + time) * 13) % 40;
                    *value = if plane == 0 { 16 + ((x / 4 + y / 4 + 3 * time) % 160 + blocks) as u8 } else { 128 };
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        buffer
    }
}

/// The brightness plane, row by row without padding.
pub fn luma(buffer: &CVPixelBuffer) -> Vec<u8> {
    // SAFETY: plane 0 is read inside the lock and within its reported size.
    unsafe {
        CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly);
        let base = CVPixelBufferGetBaseAddressOfPlane(buffer, 0) as *const u8;
        let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0);
        let (columns, rows) = (CVPixelBufferGetWidthOfPlane(buffer, 0), CVPixelBufferGetHeightOfPlane(buffer, 0));
        let mut out = Vec::with_capacity(columns * rows);
        for y in 0..rows {
            out.extend_from_slice(std::slice::from_raw_parts(base.add(y * stride), columns));
        }
        CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly);
        out
    }
}

/// Mean absolute difference between two brightness planes.
pub fn difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>() / a.len() as f64
}

/// The brightness plane of a decoded picture, or the decoder's error.
type Decoded = Result<Vec<u8>, i32>;

pub struct Decoder {
    session: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
}

impl Decoder {
    pub fn new(parameter_sets: &[Vec<u8>]) -> Decoder {
        let pointers: Vec<NonNull<u8>> =
            parameter_sets.iter().map(|s| NonNull::new(s.as_ptr() as *mut u8).unwrap()).collect();
        let sizes: Vec<usize> = parameter_sets.iter().map(Vec::len).collect();
        let mut format: *const CMFormatDescription = null();
        let mut session: *mut VTDecompressionSession = null_mut();
        let wanted = Dict::empty();
        // SAFETY: the arrays outlive the calls; out-pointers hold +1 references on success.
        unsafe {
            let status = CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                None,
                pointers.len(),
                NonNull::new(pointers.as_ptr() as *mut NonNull<u8>).unwrap(),
                NonNull::new(sizes.as_ptr() as *mut usize).unwrap(),
                4,
                None,
                NonNull::from(&mut format),
            );
            assert_eq!(status, 0, "format description");
            let format = CFRetained::from_raw(NonNull::new(format as *mut CMFormatDescription).unwrap());
            let pixel_format: &CFType = &CFNumber::new_i32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange as i32);
            wanted.set(kCVPixelBufferPixelFormatTypeKey, pixel_format);
            let status = VTDecompressionSession::create(
                None,
                &format,
                None,
                Some(cf::untyped(&wanted)),
                null(),
                NonNull::from(&mut session),
            );
            assert_eq!(status, 0, "decompression session");
            Decoder { session: CFRetained::from_raw(NonNull::new(session).unwrap()), format }
        }
    }

    /// Decodes one access unit; the brightness plane, or the decoder's error.
    pub fn decode(&self, data: &[u8]) -> Decoded {
        let sample = sample_buffer(data, &self.format);
        let result: Arc<Mutex<Option<Decoded>>> = Arc::default();
        let slot = result.clone();
        let handler = RcBlock::new(
            move |status: i32, _flags: VTDecodeInfoFlags, image: *mut CVImageBuffer, _: CMTime, _: CMTime| {
                // SAFETY: the image is valid for the duration of the handler, or null.
                let outcome = match (status, unsafe { image.as_ref() }) {
                    (0, Some(image)) => Ok(luma(image)),
                    (0, None) => Err(-1),
                    (status, _) => Err(status),
                };
                *slot.lock().unwrap() = Some(outcome);
            },
        );
        // SAFETY: valid session and sample; without the asynchronous flag the
        // handler has run when the call returns.
        let status = unsafe {
            self.session.decode_frame_with_output_handler(
                &sample,
                VTDecodeFrameFlags(0),
                null_mut(),
                RcBlock::as_ptr(&handler),
            )
        };
        let outcome = result.lock().unwrap().take();
        match (status, outcome) {
            (0, Some(outcome)) => outcome,
            (0, None) => Err(-2),
            (status, _) => Err(status),
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: valid session.
        unsafe { self.session.invalidate() };
    }
}

fn sample_buffer(data: &[u8], format: &CMFormatDescription) -> CFRetained<CMSampleBuffer> {
    // SAFETY: CoreMedia allocates the block and copies `data` into it.
    unsafe {
        let mut block: *mut CMBlockBuffer = null_mut();
        let status = CMBlockBuffer::create_with_memory_block(
            None,
            null_mut(),
            data.len(),
            None,
            null(),
            0,
            data.len(),
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        );
        assert_eq!(status, 0, "block buffer");
        let block = CFRetained::from_raw(NonNull::new(block).unwrap());
        let source = NonNull::new(data.as_ptr() as *mut c_void).unwrap();
        assert_eq!(CMBlockBuffer::replace_data_bytes(source, &block, 0, data.len()), 0);
        let timing = CMSampleTimingInfo {
            duration: kCMTimeInvalid,
            presentationTimeStamp: kCMTimeInvalid,
            decodeTimeStamp: kCMTimeInvalid,
        };
        let size = data.len();
        let mut sample: *mut CMSampleBuffer = null_mut();
        let status = CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(format),
            1,
            1,
            &timing,
            1,
            &size,
            NonNull::from(&mut sample),
        );
        assert_eq!(status, 0, "sample buffer");
        CFRetained::from_raw(NonNull::new(sample).unwrap())
    }
}
