//! The viewer's parts, shared by its two programs: `macremote-viewer`, the app
//! the user opens, and `macremote-window`, which shows one remote window. The
//! tests that run viewer and host together use `net` and `display` too.

pub mod app;
pub mod display;
pub mod headless;
pub mod helper;
pub mod icon;
pub mod launch;
pub mod net;
pub mod window;

mod awake;
mod clean;
mod input;
mod recent;
mod stats;
mod this_mac;
