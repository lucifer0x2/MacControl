//! Message types. See `codec` for the byte layout.

mod about_view;
mod debug;
mod max_res;

use crate::icon::AppIcon;
use crate::menu::{MenuItem, MenuOutcome};
use crate::view::{StartView, StopReason, ViewKey};
use crate::window::{Name, Size, WindowInfo, WindowInput, WindowState};
pub use max_res::MaxRes;

/// The version of a session with one picture, which is what the host sends in
/// `Hello` unless the session has views.
pub const PROTOCOL_VERSION: u16 = 5;
/// The oldest host a viewer still gets along with. It knows nothing of the
/// clipboard, and takes a message it does not know for a broken connection.
pub const OLDEST_HOST_VERSION: u16 = 2;
/// The first version with the clipboard as it is now. Version 3, which was
/// never released, had the text on the stream with everything else.
pub const CLIPBOARD_SINCE: u16 = 4;
/// The first version that can pause a session and go on with it later.
pub const STANDBY_SINCE: u16 = 5;
/// The first version with views. It is sent in `Hello` only when both sides
/// agreed on views while signalling; nothing else turns their messages on.
pub const VIEWS_SINCE: u16 = 6;

/// The longest text for a clipboard, in bytes of UTF-8. Longer text is neither
/// sent nor taken.
pub const MAX_CLIPBOARD_LEN: usize = 1024 * 1024;

/// Bits of `InputEvent::Pointer::buttons`.
pub mod buttons {
    pub const LEFT: u8 = 1;
    pub const RIGHT: u8 = 2;
    pub const MIDDLE: u8 = 4;
}

/// What the viewer measured over the last feedback interval (about 250 ms).
///
/// The two machines' clocks are not synchronised, so delays are the excess over
/// the lowest `arrival - capture` difference the viewer has seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Feedback {
    pub frames: u16,
    pub delay_p50_ms: u16,
    pub delay_p95_ms: u16,
    pub delay_max_ms: u16,
    pub bytes: u32,
    /// Frames the viewer could not show: given up on, or passed over on the
    /// way to a frame it could show again.
    pub lost: u16,
    /// Frames that were shown only because fragments were sent again.
    pub repaired: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputEvent {
    /// `code` is a macOS virtual keycode; `flags` are the device-independent
    /// modifier bits (`NSEventModifierFlags` and `CGEventFlags` agree on them).
    Key { code: u16, down: bool, flags: u32 },
    /// `x` and `y` are 0..1 across the host display, origin top-left.
    /// `buttons` is the set held after this event; `clicks` is the click count
    /// (2 for a double click) and only matters when a button changes.
    Pointer { x: f32, y: f32, buttons: u8, clicks: u8 },
    /// Scroll deltas, in pixels when `precise`, otherwise in lines.
    Scroll { dx: f32, dy: f32, precise: bool },
}

/// Why a side sends no text for the clipboard although it was asked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoClipboard {
    /// Empty, or something other than text.
    Nothing,
    TooLong,
    /// macOS does not let the app read it.
    Denied,
}

/// Its `Debug` output leaves out what the user typed, copied or has open.
#[derive(Clone, PartialEq)]
pub enum Message {
    // host -> viewer
    Hello {
        version: u16,
        width: u32,
        height: u32,
        locked: bool,
    },
    /// Precedes the first frame of every encoder session. `parameter_sets` are
    /// the HEVC VPS, SPS and PPS without start codes or length prefixes.
    VideoConfig {
        width: u32,
        height: u32,
        fps: u8,
        parameter_sets: Vec<Vec<u8>>,
    },
    /// `data` is one access unit as 4-byte-length-prefixed NAL units. Used
    /// when the host sends video on the stream; it can send frames as
    /// datagrams instead, see `video`.
    VideoFrame {
        number: u32,
        capture_us: u64,
        keyframe: bool,
        data: Vec<u8>,
    },
    State {
        locked: bool,
        bitrate_bps: u32,
    },
    /// The answer to `Pause`: nothing is captured or sent any more. What left
    /// before it on another way can still arrive, even after `Resumed`, and is
    /// told by the two counts.
    Paused {
        /// Every video frame with a lower number is from before the pause.
        first_frame: u32,
        /// How many messages about the clipboard the host had begun to send.
        clipboard_sent: u32,
        locked: bool,
        /// The viewer asked for the lock and the screen did not lock.
        lock_failed: bool,
    },
    /// The answer to `Resume`: the display was woken and is captured again.
    Resumed {
        locked: bool,
    },
    // viewer -> host
    Input(InputEvent),
    /// `view_width` and `view_height` are the viewer's video area in pixels,
    /// used when `cap` is `Auto`.
    MaxResolution {
        cap: MaxRes,
        view_width: u16,
        view_height: u16,
    },
    Feedback(Feedback),
    RequestKeyframe,
    /// These fragments of `frame` did not arrive; none listed means the whole
    /// frame.
    Resend {
        frame: u32,
        fragments: Vec<u16>,
    },
    /// The viewer gave up on every frame below `from` that it has not shown,
    /// and needs a frame numbered `from` or above that does not build on them.
    Recover {
        from: u32,
    },
    /// The viewer has decoded `frame`, which asked to be confirmed.
    Confirm {
        frame: u32,
    },
    /// Asks for the host's clipboard: answered with `Clipboard` or
    /// `NoClipboard`.
    RequestClipboard,
    /// Whether the host sends its clipboard by itself whenever something is
    /// copied there. Off until asked for.
    WatchClipboard {
        on: bool,
    },
    /// A `Clipboard` for the host is on its way. That one travels apart from
    /// the input and may take longer, so a paste after this has to wait for it.
    ClipboardComing,
    /// Stop the video, let go of every key and button, and keep the connection.
    /// The viewer sends nothing but `MaxResolution` from here to `Resume`, which
    /// it sends only after `Paused` has come.
    Pause {
        lock_screen: bool,
    },
    Resume,
    // Next to the stream, where large data holds nothing else up:
    // host -> viewer
    NoClipboard(NoClipboard),
    // either way
    /// Text for the other side's clipboard, at most `MAX_CLIPBOARD_LEN` long.
    Clipboard {
        text: String,
    },

    // Only in a session with views.
    // viewer -> host
    StartView(StartView),
    /// Stops this generation of the view and any older one. Always answered
    /// with `ViewStopped`, also when nothing ran.
    StopView(ViewKey),
    /// The one view whose input counts; `None` for no view at all.
    FocusView(Option<ViewKey>),
    /// Asks for the windows that can be opened: answered with `Windows`.
    ListWindows {
        request: u32,
    },
    // host -> viewer
    /// The source is valid and its capture runs. `pixels` is its full size.
    ViewStarted {
        key: ViewKey,
        pixels: Size,
    },
    /// Nothing of this generation follows.
    ViewStopped {
        key: ViewKey,
        reason: StopReason,
    },
    /// At most `MAX_WINDOWS`; what is beyond that is not sent.
    Windows {
        request: u32,
        locked: bool,
        windows: Vec<WindowInfo>,
    },
    // either way
    /// A message about one view. Make it with `Message::in_view`.
    View {
        key: ViewKey,
        message: Box<Message>,
    },
    // Inside `View` only, and only for a window:
    // viewer -> host
    WindowInput(WindowInput),
    /// Asks for a window of this many points. Answered in a `WindowState`.
    ResizeWindow {
        request: u32,
        points: Size,
    },
    /// Asks for the menus of the window's app as they are now. Answered with
    /// `Menus`, always.
    ListMenus {
        request: u32,
    },
    /// Chooses the item that `path` leads to in the newest `Menus`, which has
    /// to have this title still. Answered with `MenuPressed`, always.
    PressMenu {
        request: u32,
        path: Vec<u16>,
        title: Name,
    },
    // host -> viewer
    WindowState(WindowState),
    AppIcon(AppIcon),
    /// The window's title, whenever it is another than the one listed or said last.
    WindowTitle(Name),
    /// The menus of the menu bar of the window's app, but Apple's and the app's
    /// own; empty if they cannot be read.
    Menus {
        request: u32,
        menus: Vec<MenuItem>,
    },
    MenuPressed {
        request: u32,
        outcome: MenuOutcome,
    },
}
