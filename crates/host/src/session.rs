//! One viewer connection. Each picture goes the way capture -> encoder -> send
//! queue -> transport, see `pipeline`. What the session needs of the Mac is
//! behind `crate::stage`.
//!
//! When both sides agreed on it while signalling, the viewer says which views
//! run: see `views`. Otherwise the main display is the one picture from the
//! first moment to the last, see `single`.

mod ask;
mod brake;
mod clipboard;
mod coming;
mod context;
mod expected;
mod gate;
pub mod hands;
mod io;
mod later;
mod monitor;
mod newest;
mod outgoing;
mod owed;
mod picture;
mod pipeline;
mod reader;
mod remote;
mod report;
pub(crate) mod settling;
mod single;
mod standby;
mod teller;
mod turns;
mod typing;
mod usage;
mod user_side;
mod video;
mod views;
pub mod window_input;
mod window_side;

use crate::stage::{Stage, ThisMac};
use context::Context;
use io::Ends;
use macremote_transport::Connection;
pub use monitor::{Monitor, ViewReport, ViewState};
use outgoing::Ways;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use turns::Turns;
pub use typing::Hands as DesktopHands;
pub use video::VideoMode;

const TICK: Duration = Duration::from_millis(50);
const ADAPT_EVERY_MS: u64 = 250;
const STATE_EVERY_MS: u64 = 1_000;
const LOG_EVERY_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Encode 4:4:4 (sharper coloured text, more bits) instead of 4:2:0.
    pub chroma_444: bool,
    /// Hold this bitrate instead of adapting; the maximum-resolution setting
    /// still applies. For measurements.
    pub fixed_bitrate: Option<u32>,
    /// Log every feedback message.
    pub verbose: bool,
    /// How video frames travel. Other than on the ordered stream, the
    /// picture restarts from a recovery frame after an outage instead of
    /// playing what was missed; see the plan's "Video as datagrams" and
    /// "A stream per frame".
    pub video: VideoMode,
}

/// Serves the viewer until the connection ends.
pub fn run(connection: Connection, options: Options) -> Result<(), String> {
    run_on(Arc::new(ThisMac), connection, options, Arc::default())
}

/// `run` on a Mac of the caller's making. `monitor` can be read meanwhile.
pub fn run_on(
    stage: Arc<dyn Stage>,
    connection: Connection,
    options: Options,
    monitor: Arc<Monitor>,
) -> Result<(), String> {
    let views = connection.has_views();
    let Connection { reader, writer, datagrams, frames, bulk_reader, bulk_writer, handle } = connection;
    let ways = Ways { datagrams, mode: options.video };
    let context = Arc::new(Context {
        stage,
        options,
        queue: Arc::default(),
        frames,
        ways,
        monitor,
        epoch: Instant::now(),
        captures: Turns::default(),
        icons: Turns::default(),
    });
    let ends = Ends { reader, writer, bulk_reader, bulk_writer, handle };
    let (asks, asked) = mpsc::channel();
    if views {
        views::run(context, ends, asks, asked)
    } else {
        single::run(context, ends, asks, asked)
    }
}

#[cfg(test)]
mod tests;
