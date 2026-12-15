//! The windows of this Mac that a viewer may open: which there are, whether one
//! is still the same, and whether an event would reach it.
//!
//! `windows` lists them and `Handles` gives them the names the viewer uses.
//! `aim` decides before every event; it asks a `Desktop`, which is the `Mac`
//! here and a made-up one in tests. Titles are never logged.

mod access;
pub mod aim;
mod ax;
pub(crate) mod check;
mod desktop;
mod eligible;
mod excluded;
#[cfg(test)]
pub(crate) mod fake;
mod geometry;
mod handle;
mod icon;
mod limit;
mod list;
mod menus;
mod process;
mod refusal;
mod server;
mod silence;

pub use access::{Focus, KeysGo, Unmatched};
pub use ax::{trusted as accessibility_granted, Trouble};
pub use desktop::{Desktop, Mac};
pub use geometry::{Point, Rect, Size};
pub use handle::{Handles, Identity, Standing};
pub use icon::of_app as icon_of;
pub use limit::{Limit, Limited, Wanted};
pub use list::{is_full_screen, title_of, windows, Listed};
pub use process::Started;
pub use refusal::Refusal;
pub use server::{connect, Shown};
