//! A decoder without a picture, for the viewer without a window: it decodes
//! every frame as the window's layer would and reports the ones the decoder
//! refuses. That is how a measurement run shows that what arrived could be
//! shown, recovery frames included.

use super::{format_description, sample_buffer, FrameSink, ShowError};
use block2::RcBlock;
use objc2_core_foundation::CFRetained;
use objc2_core_media::{CMFormatDescription, CMTime};
use objc2_core_video::CVImageBuffer;
use objc2_video_toolbox::{VTDecodeFrameFlags, VTDecodeInfoFlags, VTDecompressionSession};
use std::ptr::{null, null_mut, NonNull};
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::sync::Arc;

/// The handler was not called at all.
const NO_ANSWER: i32 = -1;

struct Session {
    decoder: CFRetained<VTDecompressionSession>,
    format: CFRetained<CMFormatDescription>,
}

#[derive(Default)]
pub struct DecodeCheck {
    session: Option<Session>,
}

// SAFETY: a decompression session may be used from any thread, and the check
// is only ever used by the decoder thread.
unsafe impl Send for DecodeCheck {}

impl DecodeCheck {
    fn close(&mut self) {
        if let Some(session) = self.session.take() {
            // SAFETY: valid session; no handler runs after this.
            unsafe { session.decoder.invalidate() };
        }
    }
}

impl Drop for DecodeCheck {
    fn drop(&mut self) {
        self.close();
    }
}

impl FrameSink for DecodeCheck {
    fn clear(&mut self) {
        self.close();
    }

    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.close();
        let format = format_description(parameter_sets)?;
        let mut decoder: *mut VTDecompressionSession = null_mut();
        // SAFETY: valid format; the out-pointer holds a +1 reference on success.
        let status =
            unsafe { VTDecompressionSession::create(None, &format, None, None, null(), NonNull::from(&mut decoder)) };
        let decoder = NonNull::new(decoder).filter(|_| status == 0).ok_or(ShowError::CoreMedia(status))?;
        // SAFETY: checked just above.
        self.session = Some(Session { decoder: unsafe { CFRetained::from_raw(decoder) }, format });
        Ok(())
    }

    fn show(&mut self, data: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let session = self.session.as_ref().ok_or(ShowError::NoFormat)?;
        let sample = sample_buffer(data, &session.format, capture_us)?;
        let answer = Arc::new(AtomicI32::new(NO_ANSWER));
        let slot = answer.clone();
        let handler =
            RcBlock::new(move |status: i32, _: VTDecodeInfoFlags, image: *mut CVImageBuffer, _: CMTime, _: CMTime| {
                slot.store(if status == 0 && image.is_null() { NO_ANSWER } else { status }, SeqCst);
            });
        // SAFETY: valid session and sample; without the asynchronous flag the
        // handler has run when the call returns.
        let status = unsafe {
            session.decoder.decode_frame_with_output_handler(
                &sample,
                VTDecodeFrameFlags(0),
                null_mut(),
                RcBlock::as_ptr(&handler),
            )
        };
        match (status, answer.load(SeqCst)) {
            (0, 0) => Ok(()),
            (0, status) | (status, _) => {
                // Like the layer after a failure: nothing decodes until a keyframe.
                self.close();
                Err(ShowError::CoreMedia(status))
            }
        }
    }
}
