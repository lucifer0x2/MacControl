//! Bitrate, resolution and frame-rate control.
//!
//! Pure logic: the caller passes the time in milliseconds and the congestion
//! signals, and gets back what each view's capture and encoder should run at.
//! There is one path, so there is one `Rate`. `Budget` shares it out among the
//! views, and the `Shape` of each turns its share into a picture size. The
//! numbers are the starting values from `docs/screenshare-plan.md`.

mod budget;
mod ladder;
mod rate;
mod shape;

pub use budget::Budget;
pub use rate::{Signals, START_BITRATE};

/// What capture and encoder should run at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub bitrate_bps: u32,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[cfg(test)]
use {
    ladder::{ceiling_rung, scaled_size},
    macremote_proto::MaxRes,
    one_view::Controller,
    rate::{MAX_BITRATE, MIN_BITRATE},
};

#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod one_view;
#[cfg(test)]
mod share_tests;
#[cfg(test)]
mod tests;
