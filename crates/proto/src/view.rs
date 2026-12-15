//! Views: the pictures that one connection carries side by side, which are
//! the whole display and single windows, and what starts and stops them.

mod generations;

use crate::codec::reader::Reader;
use crate::message::MaxRes;
use crate::window::WindowHandle;
use crate::DecodeError;
pub use generations::Generations;
use std::fmt;

/// The view that shows the whole display. The viewer numbers windows from 1
/// and never uses a number twice within a connection.
pub const DESKTOP: u16 = 0;

/// What `ViewKey::prefix` puts in front of a frame outside the ordered stream.
pub const VIEW_PREFIX_LEN: usize = 6;

/// A view from one start to its stop. Everything that belongs to a view
/// carries this, and what does not match the current one is dropped.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewKey {
    pub view: u16,
    /// Chosen by the viewer; higher with every start of the view.
    pub generation: u32,
}

impl ViewKey {
    pub fn is_desktop(self) -> bool {
        self.view == DESKTOP
    }

    /// Goes in front of a `StreamHeader`, as it does in front of each datagram
    /// that `video::split_in_view` makes.
    pub fn prefix(self) -> [u8; VIEW_PREFIX_LEN] {
        let mut out = [0; VIEW_PREFIX_LEN];
        out[..2].copy_from_slice(&self.view.to_be_bytes());
        out[2..].copy_from_slice(&self.generation.to_be_bytes());
        out
    }

    /// Takes the prefix off a datagram: whose it is, and what `video::parse`
    /// reads. For streams there is `video::ViewFrames`.
    pub fn split_prefix(bytes: &[u8]) -> Result<(ViewKey, &[u8]), DecodeError> {
        let mut r = Reader { buf: bytes };
        Ok((ViewKey { view: r.u16()?, generation: r.u32()? }, r.rest()))
    }
}

/// As in `1/7`: view 1 in generation 7.
impl fmt::Display for ViewKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.view, self.generation)
    }
}

impl fmt::Debug for ViewKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// What a view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Only in the view `DESKTOP`, and nothing else is there.
    Desktop,
    Window(WindowHandle),
}

/// Asks the host to start a view. One whose generation is not above every
/// earlier one of the view is ignored, see `Generations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartView {
    pub key: ViewKey,
    pub source: Source,
    /// This and the next two as in `Message::MaxResolution`.
    pub cap: MaxRes,
    pub view_width: u16,
    pub view_height: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The viewer asked for it.
    Asked,
    /// The window was closed, or its app ended.
    SourceClosed,
    /// The host's screen is locked, which ends the views of windows.
    Locked,
    /// The handle names no window that can be shown.
    NotAvailable,
    /// The host lacks the permission to record the screen.
    NoPermission,
    CaptureFailed,
    EncoderFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prefix_is_six_bytes_and_comes_off_again() {
        let key = ViewKey { view: 0x0102, generation: 0x0304_0506 };
        assert_eq!(key.prefix(), [1, 2, 3, 4, 5, 6]);
        assert_eq!(ViewKey::split_prefix(&[1, 2, 3, 4, 5, 6, 7, 8]), Ok((key, &[7u8, 8][..])));
        assert_eq!(ViewKey::split_prefix(&key.prefix()), Ok((key, &[][..])));
        for cut in 0..VIEW_PREFIX_LEN {
            assert_eq!(ViewKey::split_prefix(&key.prefix()[..cut]), Err(DecodeError::Truncated));
        }
    }
}
