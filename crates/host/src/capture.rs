//! ScreenCaptureKit stream of the main display, or of one window.
//!
//! Frames arrive on a private dispatch queue only when something changes.
//! Needs the Screen Recording grant.

mod content;
mod frame;
mod source;

use crate::log;
use crate::stage::{Captured, PictureSink, Problem, Shot};
use block2::RcBlock;
pub use content::window_numbers;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCCaptureResolutionType, SCContentFilter, SCFrameStatus, SCStream, SCStreamConfiguration, SCStreamDelegate,
    SCStreamErrorCode, SCStreamOutput, SCStreamOutputType,
};
pub use source::Source;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// BGRA instead of 4:2:0 YCbCr, for a 4:4:4 encode.
    pub bgra: bool,
}

/// What a stream is of, as far as it is set up differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Display,
    Window,
}

/// Whether this process may capture the screen. `request` also asks the system
/// to show its prompt and list the app under Screen Recording.
pub fn access_granted(request: bool) -> bool {
    CGPreflightScreenCaptureAccess() || (request && CGRequestScreenCaptureAccess())
}

/// What an error of ScreenCaptureKit's means for the viewer.
fn problem(what: &str, error: &NSError) -> Problem {
    if error.code() == SCStreamErrorCode::UserDeclined.0 {
        return Problem::NoPermission;
    }
    Problem::Failed(format!("{what}: {}", error.localizedDescription()))
}

struct Ivars {
    sink: PictureSink,
    kind: Kind,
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
            if kind != SCStreamOutputType::Screen || frame::status(sample) != Some(SCFrameStatus::Complete) {
                return;
            }
            // SAFETY: a complete screen sample carries a pixel buffer.
            if let Some(image) = unsafe { sample.image_buffer() } {
                let window = self.ivars().kind == Kind::Window;
                let content = window.then(|| frame::content(sample)).flatten();
                (self.ivars().sink)(&Shot { image: &image, content });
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

pub struct Capture {
    stream: Retained<SCStream>,
    kind: Kind,
    _output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
    /// The system stopped the stream.
    stopped: Arc<AtomicBool>,
}

// SAFETY: the stream's methods are requests that are answered on queues of its
// own, and it names no thread it has to be used on; `Output` is only touched
// by the stream, and what is in it is `Send` and `Sync`.
unsafe impl Send for Capture {}

impl Capture {
    fn start(
        filter: &SCContentFilter,
        kind: Kind,
        config: CaptureConfig,
        sink: PictureSink,
    ) -> Result<Capture, Problem> {
        let stopped = Arc::new(AtomicBool::new(false));
        let ivars = Ivars { sink, kind, stopped: stopped.clone() };
        // SAFETY: plain initialisers on objects we own.
        let (stream, output) = unsafe {
            let output: Retained<Output> = msg_send![super(Output::alloc().set_ivars(ivars)), init];
            let stream = SCStream::initWithFilter_configuration_delegate(
                SCStream::alloc(),
                filter,
                &stream_configuration(kind, config),
                Some(ProtocolObject::from_ref(&*output)),
            );
            (stream, output)
        };
        let queue = DispatchQueue::new("dev.macremote.host.capture", None);
        // SAFETY: `output` implements SCStreamOutput and outlives the stream.
        unsafe {
            stream
                .addStreamOutput_type_sampleHandlerQueue_error(
                    ProtocolObject::from_ref(&*output),
                    SCStreamOutputType::Screen,
                    Some(&queue),
                )
                .map_err(|e| problem("addStreamOutput", &e))?;
        }
        // From here on it is stopped when it goes, also when it starts too late.
        let capture = Capture { stream, kind, _output: output, _queue: queue, stopped };
        let (tx, rx) = mpsc::channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: the pointer is valid for the duration of the handler or null.
            let _ = tx.send(unsafe { error.as_ref() }.map(|e| problem("startCapture", e)));
        });
        // SAFETY: the block is copied by the callee.
        unsafe { capture.stream.startCaptureWithCompletionHandler(Some(&done)) };
        match rx.recv_timeout(REPLY_TIMEOUT) {
            Ok(None) => Ok(capture),
            Ok(Some(problem)) => Err(problem),
            Err(_) => Err(Problem::Failed("startCapture did not answer".into())),
        }
    }
}

impl Captured for Capture {
    fn reconfigure(&self, config: CaptureConfig) {
        let done = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: as above.
            if let Some(e) = unsafe { error.as_ref() } {
                log::warn(&format!("updateConfiguration: {}", e.localizedDescription()));
            }
        });
        // SAFETY: the configuration is copied and the block retained by the callee.
        unsafe {
            self.stream.updateConfiguration_completionHandler(&stream_configuration(self.kind, config), Some(&done));
        }
    }

    /// True after a display change or an action of the user, for example.
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // SAFETY: stopping an already stopped stream only reports an error.
        unsafe { self.stream.stopCaptureWithCompletionHandler(None) };
    }
}

fn stream_configuration(kind: Kind, config: CaptureConfig) -> Retained<SCStreamConfiguration> {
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
        c.setScalesToFit(true);
        // A display's sizes come from its own aspect ratio rounded to even
        // numbers; filling avoids a one-pixel letterbox. A window may change
        // its shape at any time, and a picture that was stretched for it could
        // not be told from a good one, see `stage::Content`.
        c.setPreservesAspectRatio(kind == Kind::Window);
        // Over the desktop's picture the viewer hides its own pointer. Over a
        // window it keeps it, and there is to be exactly one.
        c.setShowsCursor(kind == Kind::Display);
        c.setQueueDepth(5);
        if kind == Kind::Window {
            c.setIgnoreShadowsSingleWindow(true);
            // All of the window, also what hangs over the edge of the display.
            c.setIgnoreGlobalClipSingleWindow(true);
            c.setCaptureResolution(SCCaptureResolutionType::Best);
        }
        c
    }
}
