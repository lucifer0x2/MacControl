//! Wire messages and framing shared by the MacControl host and viewer.
//!
//! The connection's stream carries length-prefixed binary messages:
//! `u32` length (of type plus body), `u8` type, body. All integers are big-endian.
//! Video frames can travel next to it as datagrams instead, see `video`, and
//! the clipboard's text always does, in the same framing.
//! This crate has no macOS code so that it can be tested anywhere.

mod codec;
mod framing;
mod message;
pub mod video;

pub use codec::DecodeError;
pub use framing::{read_message, write_message, MAX_MESSAGE_LEN};
pub use message::{
    buttons, Feedback, InputEvent, MaxRes, Message, NoClipboard, CLIPBOARD_SINCE, MAX_CLIPBOARD_LEN,
    OLDEST_HOST_VERSION, PROTOCOL_VERSION, STANDBY_SINCE,
};
