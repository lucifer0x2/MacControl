//! Hands HEVC frames to an `AVSampleBufferDisplayLayer`, which decodes in
//! hardware and shows each picture as soon as it is ready.

mod check;

pub use check::DecodeCheck;

use macremote_proto::ViewKey;
use objc2::rc::Retained;
use objc2_av_foundation::{
    AVQueuedSampleBufferRendering, AVQueuedSampleBufferRenderingStatus, AVSampleBufferDisplayLayer,
    AVSampleBufferVideoRenderer,
};
use objc2_core_foundation::{kCFBooleanTrue, CFBoolean, CFMutableDictionary, CFRetained, CFString};
use objc2_core_media::{
    kCMBlockBufferAssureMemoryNowFlag, kCMSampleAttachmentKey_DisplayImmediately, kCMTimeInvalid, CMBlockBuffer,
    CMFormatDescription, CMSampleBuffer, CMSampleTimingInfo, CMTime,
    CMVideoFormatDescriptionCreateFromHEVCParameterSets,
};
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};

/// The frames carry 4-byte NAL unit lengths.
const NAL_LENGTH_BYTES: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowError {
    /// No usable `VideoConfig` has arrived yet.
    NoFormat,
    /// The renderer gave up; it was flushed and needs a keyframe.
    RendererFailed,
    CoreMedia(i32),
    /// The window that shows the video did not say in time what became of it.
    NoAnswer,
}

/// Where the decoder thread puts the video.
pub trait FrameSink: Send {
    /// Installs the parameter sets (VPS, SPS, PPS) of a new encoder session.
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError>;
    /// Says which frame the next `show` is about, for a sink that has to know.
    fn announce(&mut self, _key: ViewKey, _number: u32) {}
    /// Takes one access unit for immediate display.
    fn show(&mut self, data: &[u8], capture_us: u64) -> Result<(), ShowError>;
    /// Takes away the picture that is shown, and the format.
    fn clear(&mut self);
}

/// The decoding end of the layer, usable from the network thread.
pub struct VideoSink {
    renderer: Retained<AVSampleBufferVideoRenderer>,
    format: Option<CFRetained<CMFormatDescription>>,
}

// SAFETY: AVSampleBufferVideoRenderer accepts enqueue and flush from any thread,
// and the sink is only ever used by one thread at a time.
unsafe impl Send for VideoSink {}

impl VideoSink {
    pub fn new(layer: &AVSampleBufferDisplayLayer) -> VideoSink {
        // SAFETY: plain property read.
        VideoSink { renderer: unsafe { layer.sampleBufferRenderer() }, format: None }
    }
}

impl FrameSink for VideoSink {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        self.format = None;
        self.format = Some(format_description(parameter_sets)?);
        Ok(())
    }

    fn show(&mut self, data: &[u8], capture_us: u64) -> Result<(), ShowError> {
        let format = self.format.as_ref().ok_or(ShowError::NoFormat)?;
        // SAFETY: plain calls on a valid renderer.
        unsafe {
            if self.renderer.status() == AVQueuedSampleBufferRenderingStatus::Failed
                || self.renderer.requiresFlushToResumeDecoding()
            {
                self.renderer.flush();
                self.format = None;
                return Err(ShowError::RendererFailed);
            }
        }
        let sample = sample_buffer(data, format, capture_us)?;
        // SAFETY: a complete, ready sample buffer.
        unsafe { self.renderer.enqueueSampleBuffer(&sample) };
        Ok(())
    }

    fn clear(&mut self) {
        self.format = None;
        // SAFETY: the renderer takes a flush from any thread.
        unsafe { self.renderer.flushWithRemovalOfDisplayedImage_completionHandler(true, None) };
    }
}

/// The format of a stream with these parameter sets.
fn format_description(parameter_sets: &[Vec<u8>]) -> Result<CFRetained<CMFormatDescription>, ShowError> {
    {
        let pointers: Vec<NonNull<u8>> =
            parameter_sets.iter().filter_map(|s| NonNull::new(s.as_ptr() as *mut u8)).collect();
        let sizes: Vec<usize> = parameter_sets.iter().map(Vec::len).collect();
        if pointers.len() < 3 || pointers.len() != sizes.len() {
            return Err(ShowError::NoFormat);
        }
        let mut format: *const CMFormatDescription = null();
        // SAFETY: both arrays have `pointers.len()` entries and outlive the call,
        // which copies the parameter sets.
        let status = unsafe {
            CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                None,
                pointers.len(),
                NonNull::new(pointers.as_ptr() as *mut NonNull<u8>).expect("non-empty"),
                NonNull::new(sizes.as_ptr() as *mut usize).expect("non-empty"),
                NAL_LENGTH_BYTES,
                None,
                NonNull::from(&mut format),
            )
        };
        let format = NonNull::new(format as *mut CMFormatDescription).filter(|_| status == 0);
        // SAFETY: on success the call returned a +1 reference.
        Ok(unsafe { CFRetained::from_raw(format.ok_or(ShowError::CoreMedia(status))?) })
    }
}

fn sample_buffer(
    data: &[u8],
    format: &CMFormatDescription,
    capture_us: u64,
) -> Result<CFRetained<CMSampleBuffer>, ShowError> {
    let check = |status: i32| if status == 0 { Ok(()) } else { Err(ShowError::CoreMedia(status)) };
    let source = NonNull::new(data.as_ptr() as *mut c_void).ok_or(ShowError::CoreMedia(0))?;
    // SAFETY: CoreMedia allocates the block and copies `data` into it; every
    // out-pointer is checked before use and holds a +1 reference.
    unsafe {
        let mut block: *mut CMBlockBuffer = null_mut();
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
        let block = CFRetained::from_raw(NonNull::new(block).ok_or(ShowError::CoreMedia(0))?);
        check(CMBlockBuffer::replace_data_bytes(source, &block, 0, data.len()))?;

        let timing = CMSampleTimingInfo {
            duration: kCMTimeInvalid,
            presentationTimeStamp: CMTime::new(capture_us as i64, 1_000_000),
            decodeTimeStamp: kCMTimeInvalid,
        };
        let size = data.len();
        let mut sample: *mut CMSampleBuffer = null_mut();
        check(CMSampleBuffer::create_ready(
            None,
            Some(&block),
            Some(format),
            1,
            1,
            &timing,
            1,
            &size,
            NonNull::from(&mut sample),
        ))?;
        let sample = CFRetained::from_raw(NonNull::new(sample).ok_or(ShowError::CoreMedia(0))?);

        // Show it now instead of at its timestamp: there is no shared clock.
        if let (Some(attachments), Some(yes)) = (sample.sample_attachments_array(true), kCFBooleanTrue) {
            if attachments.count() > 0 {
                let first = attachments.value_at_index(0) as *const CFMutableDictionary;
                CFMutableDictionary::set_value(
                    Some(&*first),
                    kCMSampleAttachmentKey_DisplayImmediately as *const CFString as *const c_void,
                    yes as *const CFBoolean as *const c_void,
                );
            }
        }
        Ok(sample)
    }
}
