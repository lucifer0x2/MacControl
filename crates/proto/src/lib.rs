//! Wire messages and framing shared by the MacControl host and viewer.
//!
//! The connection's stream carries length-prefixed binary messages:
//! `u32` length (of type plus body), `u8` type, body. All integers are big-endian.
//! Video frames can travel next to it as datagrams instead, see `video`, and
//! the clipboard's text always does, in the same framing.
//! When both sides agreed on it while signalling, a session carries several
//! pictures side by side, see `view`.
//! This crate has no macOS code so that it can be tested anywhere.

mod codec;
mod framing;
mod icon;
mod menu;
mod message;
pub mod video;
mod view;
mod window;

pub use codec::DecodeError;
pub use framing::{read_message, write_message, MAX_MESSAGE_LEN};
pub use icon::{AppIcon, MAX_ICON_LEN, MAX_ICON_SIDE};
pub use menu::{MenuItem, MenuOutcome, MAX_MENU_DEPTH, MAX_MENU_ITEMS};
pub use message::{
    buttons, Feedback, InputEvent, MaxRes, Message, NoClipboard, CLIPBOARD_SINCE, MAX_CLIPBOARD_LEN,
    OLDEST_HOST_VERSION, PROTOCOL_VERSION, STANDBY_SINCE, VIEWS_SINCE,
};
pub use view::{Generations, Source, StartView, StopReason, ViewKey, DESKTOP, VIEW_PREFIX_LEN};
pub use window::{
    Control, Name, ScrollPhase, Size, ViewOnly, WindowEvent, WindowHandle, WindowInfo, WindowInput, WindowState,
    MAX_NAME_LEN, MAX_WINDOWS,
};
