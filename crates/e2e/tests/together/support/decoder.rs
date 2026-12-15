//! What becomes of a frame: the mark of its picture, read off what the Mac's
//! decoder makes of it, or off the frame itself if the fake encoder made it.

use block2::RcBlock;
use macremote_host::synthetic::encoder;
use macremote_host::synthetic::pictures::{self, Mark};
use macremote_viewer::display::ShowError;
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    kCMBlockBufferAssureMemoryNowFlag, kCMTimeInvalid, CMBlockBuffer, CMFormatDescription, CMSampleBuffer,
    CMSampleTimingInfo, CMTime, CMVideoFormatDescriptionCreateFromHEVCParameterSets,
};
use objc2_core_video::{CVImageBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use objc2_video_toolbox::{VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionSession};
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::sync::{Arc, Mutex};

pub type Decoded = Result<(Mark, (u32, u32)), ShowError>;

/// The decoder gave a picture, but one without a legible mark.
pub const NO_MARK: ShowError = ShowError::CoreMedia(-1);

pub trait Decoder: Send {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError>;
    fn decode(&mut self, data: &[u8]) -> Decoded;
    /// Nothing can be decoded before another `configure`.
    fn forget(&mut self);
}

/// For the frames of `macremote_host::synthetic::encoder`.
#[derive(Default)]
pub struct Reader {
    configured: bool,
}

impl Decoder for Reader {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.configured = parameter_sets.len() == 3;
        self.configured.then_some(()).ok_or(ShowError::NoFormat)
    }
    fn decode(&mut self, data: &[u8]) -> Decoded {
        if !self.configured {
            return Err(ShowError::NoFormat);
        }
        encoder::read(data).ok_or(NO_MARK)
    }
    fn forget(&mut self) {
        self.configured = false;
    }
}

/// The Mac's own.
#[derive(Default)]
pub struct VideoToolbox(Option<Session>);

struct Session {
    decoder: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
}

// SAFETY: a decompression session may be used from any thread, and only the
// view's decoder thread has this one.
unsafe impl Send for VideoToolbox {}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: valid session; no handler runs after this.
        unsafe { self.decoder.invalidate() };
    }
}

fn check(status: i32) -> Result<(), ShowError> {
    (status == 0).then_some(()).ok_or(ShowError::CoreMedia(status))
}

impl Session {
    fn new(parameter_sets: &[Vec<u8>]) -> Result<Session, ShowError> {
        let pointers: Vec<NonNull<u8>> =
            parameter_sets.iter().filter_map(|set| NonNull::new(set.as_ptr() as *mut u8)).collect();
        let sizes: Vec<usize> = parameter_sets.iter().map(Vec::len).collect();
        if pointers.len() < 3 {
            return Err(ShowError::NoFormat);
        }
        let mut format: *const CMFormatDescription = null();
        let mut decoder: *mut VTDecompressionSession = null_mut();
        // SAFETY: the arrays outlive the call; the out-pointers are checked and
        // hold +1 references on success.
        unsafe {
            check(CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                None,
                pointers.len(),
                NonNull::new(pointers.as_ptr() as *mut NonNull<u8>).unwrap(),
                NonNull::new(sizes.as_ptr() as *mut usize).unwrap(),
                4,
                None,
                NonNull::from(&mut format),
            ))?;
            let format = CFRetained::from_raw(NonNull::new(format as *mut CMFormatDescription).unwrap());
            let out = NonNull::from(&mut decoder);
            check(VTDecompressionSession::create(None, &format, None, None, null(), out))?;
            Ok(Session { decoder: CFRetained::from_raw(NonNull::new(decoder).unwrap()), format })
        }
    }

    fn decode(&self, data: &[u8]) -> Decoded {
        let sample = sample(data, &self.format)?;
        let outcome: Arc<Mutex<Option<Decoded>>> = Arc::default();
        let slot = outcome.clone();
        let handler =
            RcBlock::new(move |status: i32, _: VTDecodeInfoFlags, image: *mut CVImageBuffer, _: CMTime, _: CMTime| {
                // SAFETY: the image is valid while the handler runs, or null.
                let decoded = match unsafe { image.as_ref() } {
                    Some(image) if status == 0 => {
                        let size = (CVPixelBufferGetWidth(image) as u32, CVPixelBufferGetHeight(image) as u32);
                        pictures::read(image).map(|mark| (mark, size)).ok_or(NO_MARK)
                    }
                    _ => Err(ShowError::CoreMedia(status)),
                };
                *slot.lock().unwrap() = Some(decoded);
            });
        // SAFETY: valid session and sample; without the asynchronous flag the
        // handler has run when the call returns.
        check(unsafe {
            self.decoder.decode_frame_with_output_handler(
                &sample,
                VTDecodeFrameFlags(0),
                null_mut(),
                RcBlock::as_ptr(&handler),
            )
        })?;
        let decoded = outcome.lock().unwrap().take();
        decoded.unwrap_or(Err(ShowError::NoAnswer))
    }
}

fn sample(data: &[u8], format: &CMFormatDescription) -> Result<CFRetained<CMSampleBuffer>, ShowError> {
    let (mut block, mut sample): (*mut CMBlockBuffer, *mut CMSampleBuffer) = (null_mut(), null_mut());
    // SAFETY: CoreMedia allocates the block and copies `data` into it; the
    // out-pointers hold +1 references on success.
    unsafe {
        let invalid = kCMTimeInvalid;
        check(CMBlockBuffer::create_with_memory_block(
            None,
            null_mut(),
            data.len(),
            None,
            null(),
            0,
            data.len(),
            kCMBlockBufferAssureMemoryNowFlag,
            NonNull::from(&mut block),
        ))?;
        let block = CFRetained::from_raw(NonNull::new(block).unwrap());
        let source = NonNull::new(data.as_ptr() as *mut c_void).unwrap();
        check(CMBlockBuffer::replace_data_bytes(source, &block, 0, data.len()))?;
        let timing = CMSampleTimingInfo { duration: invalid, presentationTimeStamp: invalid, decodeTimeStamp: invalid };
        let (size, out) = (data.len(), NonNull::from(&mut sample));
        check(CMSampleBuffer::create_ready(None, Some(&block), Some(format), 1, 1, &timing, 1, &size, out))?;
        Ok(CFRetained::from_raw(NonNull::new(sample).unwrap()))
    }
}

impl Decoder for VideoToolbox {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.0 = None;
        self.0 = Some(Session::new(parameter_sets)?);
        Ok(())
    }
    fn decode(&mut self, data: &[u8]) -> Decoded {
        let decoded = self.0.as_ref().ok_or(ShowError::NoFormat)?.decode(data);
        if decoded.is_err() {
            // Like the layer after a failure: nothing decodes until a key frame.
            self.0 = None;
        }
        decoded
    }
    fn forget(&mut self) {
        self.0 = None;
    }
}
