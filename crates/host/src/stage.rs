//! What a session needs of the Mac it runs on, behind one trait: `ThisMac` is
//! the real one, and a test brings a made-up one (see `synthetic`), so that
//! the session, the encoder and QUIC can be tried without a screen to record.
//!
//! The session calls from several of its threads. Nothing here may ask the
//! user for a permission.

mod content;
mod look;
mod mac;

pub use crate::capture::CaptureConfig;
pub use crate::encoder::{Counters, EncodedFrame, EncodedSink, Encoder};
pub use crate::session::hands::{CurrentGeometry, Geometry, Report, Reports, WindowHands};
pub use crate::session::DesktopHands;
pub use crate::window::{Identity, Listed, Size as Points};
pub use content::Content;
pub use mac::ThisMac;

use objc2_core_video::CVPixelBuffer;
use std::fmt;
use std::sync::Arc;

pub trait Stage: Send + Sync + 'static {
    /// The main display's size in pixels, if there is a display to show.
    fn display_size(&self) -> Option<(u32, u32)>;
    /// Another one whenever another display becomes the main one.
    fn display_id(&self) -> u32;
    /// Whether there is a display that is not asleep.
    fn display_awake(&self) -> bool;
    fn is_locked(&self) -> bool;
    /// Locks the screen and waits until it is. Returns whether it is.
    fn lock_screen(&self) -> bool;
    /// Wakes the display, as a user who comes back does.
    fn declare_activity(&self);
    /// In force until what it returns is dropped.
    fn keep_awake(&self, what: StaysAwake) -> Box<dyn Send>;

    /// Looks up what is to be captured. Can take seconds.
    fn find(&self, subject: &Subject) -> Result<Box<dyn Found>, Problem>;
    /// The encoder of one view, or an error that says why there is none.
    fn encoder(&self, settings: EncoderSettings, sink: EncodedSink) -> Arc<dyn Encode> {
        Arc::new(Encoder::new(settings.bitrate, settings.fps, settings.chroma_444, sink))
    }

    /// The windows that can be opened. Not asked while the screen is locked.
    fn windows(&self) -> Vec<Listed>;
    /// Where a window stands now. Asked many times a second.
    fn look_at(&self, window: &Identity) -> Seen;
    /// Whether it is in full screen. Such a window is neither listed nor opened;
    /// one that gets there while it is open stays so.
    fn is_full_screen(&self, _window: &Identity) -> bool {
        false
    }
    /// The icon of the window's app, as a PNG.
    fn icon(&self, window: &Identity) -> Option<Vec<u8>>;
    /// The window's title as a list would give it; `None` while it has none or
    /// it cannot be read. Asked about once a second while the window is open.
    fn title(&self, _window: &Identity) -> Option<String> {
        None
    }

    /// Called on the session's input thread, where what it returns stays.
    fn desktop_hands(&self) -> Box<dyn DesktopHands>;
    /// The same for a window that has just been opened.
    fn window_hands(&self, window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports) -> Box<dyn WindowHands>;

    /// The name of the pasteboard to use instead of the user's own.
    fn pasteboard(&self) -> Option<String> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaysAwake {
    /// And with it the Mac.
    Display,
    /// Only the Mac; its display may go to sleep.
    System,
}

/// What a view shows. A capture never changes over to anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// Whatever is the main display.
    Display,
    Window(Identity),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seen {
    OnScreen(Points),
    /// Minimised, hidden or in another Space.
    OffScreen,
    /// Closed, its app ended, or its numbers belong to something else now.
    Gone,
}

/// The size of what is captured, without any scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub points: Points,
    pub pixels: (u32, u32),
}

/// What `Stage::find` found, ready to be captured.
pub trait Found: Send {
    fn surface(&self) -> Surface;
    /// Waits until the capture runs, or does not. Can take seconds.
    fn start(self: Box<Self>, config: CaptureConfig, sink: PictureSink) -> Result<Box<dyn Captured>, Problem>;
}

/// A running capture, which ends when this goes.
pub trait Captured: Send {
    /// Changes size, frame rate or pixel format without a restart.
    fn reconfigure(&self, config: CaptureConfig);
    /// The system has stopped it.
    fn stopped(&self) -> bool;
}

/// One new picture.
pub struct Shot<'a> {
    pub image: &'a CVPixelBuffer,
    /// What part of the picture is the window, and how much it was scaled.
    /// `None` for a display, which always fills it.
    pub content: Option<Content>,
}

/// Called with each new picture, on a thread of the capture's own. A picture
/// that comes after the session is done with a capture is dropped there.
pub type PictureSink = Box<dyn Fn(&Shot) + Send + Sync>;

/// Why there is no picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// This program may not record the screen.
    NoPermission,
    /// The window is not there any more.
    NoSource,
    Failed(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NoPermission => f.write_str("the Screen Recording permission is missing"),
            Problem::NoSource => f.write_str("the window is gone"),
            Problem::Failed(why) => f.write_str(why),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncoderSettings {
    pub bitrate: u32,
    pub fps: u32,
    pub chroma_444: bool,
}

/// Turns the pictures of one view into frames, in order. See `Encoder`.
pub trait Encode: Send + Sync {
    fn encode(&self, image: &CVPixelBuffer, capture_us: u64);
    /// Encodes the last picture once more if a key or recovery frame is wanted
    /// and nothing moves.
    fn encode_again_if_requested(&self, capture_us: u64);
    /// The last picture is out of date: it is not encoded again.
    fn forget_picture(&self);
    fn set_bitrate(&self, bitrate: u32);
    fn set_fps(&self, fps: u32);
    fn request_keyframe(&self);
    fn request_recovery(&self);
    /// The viewer holds the frame that carried this token.
    fn acknowledge(&self, ltr_token: i64);
    /// Takes no pictures until `resume`. Once this returns nothing comes out
    /// of those it has taken, either.
    fn pause(&self);
    fn resume(&self);
    fn counters(&self) -> Arc<Counters>;
}
