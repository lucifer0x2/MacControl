//! ScreenCaptureKit stream of the main display.
//!
//! Frames arrive on a private dispatch queue only when the screen changes.
//! Needs the Screen Recording grant.

mod content;

use crate::{cf, log};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::CFDictionary;
use objc2_core_graphics::{
    CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID, CGPreflightScreenCaptureAccess,
    CGRequestScreenCaptureAccess,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, CVPixelBuffer};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCFrameStatus, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamFrameInfoStatus,
    SCStreamOutput, SCStreamOutputType,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// Called on the capture queue with each new picture.
pub type FrameSink = Box<dyn Fn(&CVPixelBuffer) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// BGRA instead of 4:2:0 YCbCr, for a 4:4:4 encode.
    pub bgra: bool,
}

/// Whether this process may capture the screen. `request` also asks the system
/// to show its prompt and list the app under Screen Recording.
pub fn access_granted(request: bool) -> bool {
    CGPreflightScreenCaptureAccess() || (request && CGRequestScreenCaptureAccess())
}

/// Pixel size of the main display's current mode.
pub fn native_size() -> Option<(u32, u32)> {
    let mode = CGDisplayCopyDisplayMode(CGMainDisplayID())?;
    let (w, h) = (CGDisplayMode::pixel_width(Some(&mode)), CGDisplayMode::pixel_height(Some(&mode)));
    (w > 0 && h > 0).then_some((w as u32, h as u32))
}

struct Ivars {
    sink: FrameSink,
    stopped: Arc<AtomicBool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and `Output` has no Drop.
    #[unsafe(super(NSObject))]
    #[name = "MacRemoteCaptureOutput"]
    #[ivars = Ivars]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Screen || frame_status(sample) != Some(SCFrameStatus::Complete) {
                return;
            }
            // SAFETY: a complete screen sample carries a pixel buffer.
            if let Some(image) = unsafe { sample.image_buffer() } {
                (self.ivars().sink)(&image);
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn did_stop(&self, _stream: &SCStream, error: &NSError) {
            log::warn(&format!("capture stopped: {}", error.localizedDescription()));
            self.ivars().stopped.store(true, Ordering::SeqCst);
        }
    }
);

fn frame_status(sample: &CMSampleBuffer) -> Option<SCFrameStatus> {
    // SAFETY: the attachments array holds one dictionary per sample, and
    // SCStreamFrameInfoStatus maps to a number.
    unsafe {
        let attachments = sample.sample_attachments_array(false)?;
        if attachments.count() == 0 {
            return None;
        }
        let info = &*(attachments.value_at_index(0) as *const CFDictionary);
        cf::get_i64(info, SCStreamFrameInfoStatus).map(|v| SCFrameStatus(v as isize))
    }
}

pub struct Capture {
    stream: Retained<SCStream>,
    _output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
    stopped: Arc<AtomicBool>,
}

impl Capture {
    pub fn start(config: CaptureConfig, sink: FrameSink) -> Result<Capture, String> {
        let content = content::with_a_display()?;
        // SAFETY: plain property reads and initialisers on objects we own.
        let stream_and_output = unsafe {
            let main = CGMainDisplayID();
            let displays = content.displays();
            let display = displays
                .iter()
                .find(|d| d.displayID() == main)
                .or_else(|| displays.firstObject())
                .ok_or("ScreenCaptureKit reports no display")?;
            let filter =
                SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &NSArray::new());
            let stopped = Arc::new(AtomicBool::new(false));
            let ivars = Ivars { sink, stopped: stopped.clone() };
            let output: Retained<Output> = msg_send![super(Output::alloc().set_ivars(ivars)), init];
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                &filter,
                &stream_configuration(config),
                Some(ProtocolObject::from_ref(&*output)),
            );
            (stream, output, stopped)
        };
        let (stream, output, stopped) = stream_and_output;
        let queue = DispatchQueue::new("dev.macremote.host.capture", None);
        // SAFETY: `output` implements SCStreamOutput and outlives the stream.
        unsafe {
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|e| format!("addStreamOutput: {}", e.localizedDescription()))?;
        }
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: the pointer is valid for the duration of the handler or null.
            let _ = tx.send(unsafe { error.as_ref() }.map(|e| e.localizedDescription().to_string()));
        });
        // SAFETY: the block is copied by the callee.
        unsafe { stream.startCaptureWithCompletionHandler(Some(&done)) };
        match rx.recv_timeout(REPLY_TIMEOUT) {
            Ok(None) => Ok(Capture { stream, _output: output, _queue: queue, stopped }),
            Ok(Some(error)) => Err(format!("startCapture: {error}")),
            Err(_) => Err("startCapture did not answer".into()),
        }
    }

    /// Changes size, frame rate or pixel format without restarting the stream.
    pub fn reconfigure(&self, config: CaptureConfig) {
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: as above.
            if let Some(e) = unsafe { error.as_ref() } {
                log::warn(&format!("updateConfiguration: {}", e.localizedDescription()));
            }
        });
        // SAFETY: the configuration is copied and the block retained by the callee.
        unsafe {
            self.stream.updateConfiguration_completionHandler(&stream_configuration(config), Some(&done));
        }
    }

    /// True once the system has stopped the stream (display change, user action).
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: stopping an already stopped stream only reports an error.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

fn stream_configuration(config: CaptureConfig) -> Retained<SCStreamConfiguration> {
    // SAFETY: plain property setters on a new object.
    unsafe {
        let c = SCStreamConfiguration::new();
        c.setWidth(config.width as usize);
        c.setHeight(config.height as usize);
        c.setMinimumFrameInterval(CMTime::new(1, config.fps.max(1) as i32));
        c.setPixelFormat(if config.bgra {
            kCVPixelFormatType_32BGRA
        } else {
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        });
        // The sizes come from the display's own aspect ratio rounded to even
        // numbers; filling avoids a one-pixel letterbox.
        c.setScalesToFit(true);
        c.setPreservesAspectRatio(false);
        c.setShowsCursor(true);
        c.setQueueDepth(5);
        c
    }
}
