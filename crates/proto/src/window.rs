//! A single window of the host: how it is listed, what state it is in and
//! the input for it.

mod name;
mod scroll;

pub use name::{Name, MAX_NAME_LEN};
pub use scroll::ScrollPhase;
use std::fmt;

/// The most windows one `Message::Windows` lists.
pub const MAX_WINDOWS: usize = 200;

/// Stands for a window of the host within one connection. The host makes it
/// up at random; it is neither the window's ID nor anything else that means
/// something outside the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowHandle(pub u64);

/// Width and height, in points or in pixels as the field that holds it says.
/// Neither is 0 or above `MAX_SIDE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    width: u16,
    height: u16,
}

impl Size {
    /// More than any display or video encoder of a Mac has.
    pub const MAX_SIDE: u16 = 16_384;

    pub fn new(width: u32, height: u32) -> Option<Size> {
        let side = |side: u32| u16::try_from(side).ok().filter(|side| (1..=Size::MAX_SIDE).contains(side));
        Some(Size { width: side(width)?, height: side(height)? })
    }

    pub fn width(self) -> u32 {
        self.width.into()
    }

    pub fn height(self) -> u32 {
        self.height.into()
    }
}

/// One window in the list the user picks from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub handle: WindowHandle,
    pub app: Name,
    pub title: Name,
    pub points: Size,
}

/// What the host says of a window that is shown: once it is open, and again
/// whenever something here changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowState {
    /// Counts the sizes the window has had in this generation of its view.
    pub geometry: u32,
    pub points: Size,
    /// The size of the picture at full resolution.
    pub pixels: Size,
    /// The first video frame that shows this geometry.
    pub first_frame: u32,
    pub control: Control,
    /// The newest `Message::ResizeWindow` this answers. `points` is what came
    /// of it, which need not be what was asked for.
    pub resize: Option<u32>,
}

/// Whether the window takes input from the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Allowed,
    ViewOnly(ViewOnly),
}

/// Why a window can be seen but not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewOnly {
    /// The host lacks the Accessibility permission.
    NoPermission,
    /// The host cannot tell for certain which window it would be using.
    NotIdentified,
    /// The app waits for an answer in a dialog that this view does not show.
    Dialog,
    /// Minimized, hidden or in another Space.
    NotOnScreen,
    /// A menu of the app is open, which this view does not show. Only Escape,
    /// which closes it, and the pointer inside the window are taken.
    Menu,
    /// Another window has the host's keyboard, for example one that the app has
    /// just opened. A click into this one brings it back.
    Behind,
    /// The app answers too slowly for keys to be delivered safely. Some that
    /// were typed were dropped, and so is all that follows until the user has
    /// stopped typing: a text must not arrive with holes in it.
    Busy,
}

impl Control {
    /// Whether a press of this key goes to the window now. `code` is a macOS
    /// virtual keycode, `flags` as in `WindowEvent::Key`.
    pub fn takes_key(self, code: u16, flags: u32) -> bool {
        match self {
            Control::Allowed => true,
            Control::ViewOnly(ViewOnly::Menu) => code == ESCAPE_KEY && flags & MODIFIER_FLAGS == 0,
            Control::ViewOnly(_) => false,
        }
    }

    /// Whether the window takes presses, moves and scrolling of the pointer now.
    pub fn takes_pointer(self) -> bool {
        matches!(self, Control::Allowed | Control::ViewOnly(ViewOnly::Menu | ViewOnly::Behind | ViewOnly::Busy))
    }
}

const ESCAPE_KEY: u16 = 53;
/// Shift, Control, Option and Command, as `NSEventModifierFlags` has them.
const MODIFIER_FLAGS: u32 = 0x1E_0000;

/// Input for a window, as aimed at the window the viewer had on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowInput {
    /// The geometry of the picture the user saw, see `WindowState`.
    pub geometry: u32,
    pub event: WindowEvent,
}

/// Like `InputEvent`, but `x` and `y` are 0..1 across the window's frame, with
/// the origin at the top left, and scrolling has a position and a phase too. Reading one
/// only makes sure that positions are finite: a drag can leave the window, and
/// what that means is for the host to decide.
#[derive(Clone, Copy, PartialEq)]
pub enum WindowEvent {
    Key { code: u16, down: bool, flags: u32 },
    Pointer { x: f32, y: f32, buttons: u8, clicks: u8 },
    Scroll { x: f32, y: f32, dx: f32, dy: f32, precise: bool, phase: ScrollPhase },
}

/// Says nothing of which key it was: that is what the user types.
impl fmt::Debug for WindowEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WindowEvent::Key { down, .. } => f.debug_struct("Key").field("down", down).finish_non_exhaustive(),
            WindowEvent::Pointer { x, y, buttons, clicks } => {
                write!(f, "Pointer({x}, {y}, buttons {buttons:#b}, clicks {clicks})")
            }
            WindowEvent::Scroll { x, y, dx, dy, precise, phase } => {
                write!(f, "Scroll({x}, {y}, by {dx}, {dy}, precise {precise}, {phase:?})")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_menu_can_only_be_closed() {
        let menu = Control::ViewOnly(ViewOnly::Menu);
        assert!(menu.takes_key(ESCAPE_KEY, 0) && menu.takes_key(ESCAPE_KEY, 0x1_0000), "caps lock changes nothing");
        assert!(!menu.takes_key(ESCAPE_KEY, 0x10_0000), "with Command it is something else");
        assert!(!menu.takes_key(36, 0), "Return would choose something unseen");
        assert!(menu.takes_pointer(), "a click beside the menu closes it");
        let behind = Control::ViewOnly(ViewOnly::Behind);
        assert!(!behind.takes_key(ESCAPE_KEY, 0) && behind.takes_pointer(), "a click brings it back");
        let busy = Control::ViewOnly(ViewOnly::Busy);
        assert!(!busy.takes_key(ESCAPE_KEY, 0) && busy.takes_pointer());
        let dialog = Control::ViewOnly(ViewOnly::Dialog);
        assert!(!dialog.takes_key(ESCAPE_KEY, 0) && !dialog.takes_pointer());
        assert!(Control::Allowed.takes_key(36, 0) && Control::Allowed.takes_pointer());
    }

    #[test]
    fn a_size_has_no_empty_and_no_absurd_side() {
        let size = Size::new(1, Size::MAX_SIDE.into()).unwrap();
        assert_eq!((size.width(), size.height()), (1, 16_384));
        for (width, height) in [(0, 5), (5, 0), (16_385, 5), (5, 65_537), (u32::MAX, 5)] {
            assert_eq!(Size::new(width, height), None, "{width}x{height}");
        }
    }
}
