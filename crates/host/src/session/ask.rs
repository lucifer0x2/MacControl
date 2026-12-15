//! What the session's loop is asked to do, by the reader thread for the most
//! part. That has dealt with the input and the clipboard by then.

use super::hands::Report;
use super::remote::Remote;
use macremote_proto::{StartView, ViewKey};
use std::sync::Arc;

pub enum Ask {
    Pause {
        lock_screen: bool,
        /// For `Message::Paused`.
        clipboard_sent: u32,
    },
    Resume,
    // Only with views:
    /// With what the viewer says about the view from now on.
    Start(StartView, Arc<Remote>),
    Stop(ViewKey),
    Focus(Option<ViewKey>),
    List {
        request: u32,
    },
    /// The hands of a window have something to say.
    Report(ViewKey, Report),
    /// Something that took its time is done.
    Look,
    /// The connection is over.
    End,
}
