//! The Mac's clipboard, for the host and the viewer alike. Text only.
//!
//! [`Clipboard`] is a thread that does what it is asked and tells what came of
//! it. It is a thread of its own because reading can take as long as the user
//! takes to answer: macOS may ask whether this app may read what another one
//! copied, and on the host that question has to show up in the video first.

mod board;
mod worker;

pub use worker::{Clipboard, Told};

/// Longer text is not sent: it would hold up input and, on an ordered stream,
/// the video.
pub const MAX_LEN: usize = 1024 * 1024;
