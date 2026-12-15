//! MacControl host: shares this Mac's main display with one viewer at a time.
//!
//! Meant to run as a LaunchAgent in the user's GUI session from a signed app
//! bundle, so that the Screen Recording and Accessibility grants attach to it.
//! `macremote-host on` installs that agent and `off` removes it.
//!
//! A library, so that tests outside this crate can run a session. The program
//! `macremote-host` is only a call of `program::run`.

mod adapt;
mod agent;
mod args;
mod capture;
mod cf;
mod control;
mod display;
mod encoder;
mod input;
mod lock;
mod log;
mod other_host;
mod power;
pub mod program;
mod sendq;
mod serve;
pub mod session;
mod shutdown;
pub mod stage;
mod status_file;
#[cfg(any(test, feature = "synthetic"))]
pub mod synthetic;
pub mod window;
