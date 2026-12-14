//! The main display: which one it is and how large.
//!
//! When a Mac's only lit display goes to sleep, macOS puts a virtual display
//! with a new ID in its place and takes it away again when the real one wakes.
//! A process that was running by then sees the new ID, but
//! `CGDisplayCopyDisplayMode` gives it nothing for a display that appeared
//! after its own start; a process started later reads it without trouble. The
//! host runs for days, so it leaves the reading to a fresh copy of itself.

use crate::log;
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The command under which this program prints the size and exits.
pub const SIZE_COMMAND: &str = "display-size";
/// While one display takes over from another there may be none for a moment.
const SIZE_WAIT: Duration = Duration::from_secs(5);
const SIZE_RETRY: Duration = Duration::from_millis(250);

/// Changes when another display becomes the main one.
pub fn main_id() -> u32 {
    CGMainDisplayID()
}

/// Pixel size of the main display's current mode, as a new process sees it.
pub fn size() -> Option<(u32, u32)> {
    let asked = std::env::current_exe()
        .and_then(|program| Command::new(program).arg(SIZE_COMMAND).stdin(Stdio::null()).output())
        .map_err(|error| log::warn(&format!("cannot run {SIZE_COMMAND}: {error}")));
    match asked {
        Ok(output) => parse(&String::from_utf8_lossy(&output.stdout)),
        Err(()) => size_seen_here(),
    }
}

/// `size`, waiting a little for a display to be there.
pub fn size_when_there() -> Option<(u32, u32)> {
    let deadline = Instant::now() + SIZE_WAIT;
    loop {
        let size = size();
        if size.is_some() || Instant::now() >= deadline {
            return size;
        }
        std::thread::sleep(SIZE_RETRY);
    }
}

/// What `SIZE_COMMAND` runs.
pub fn print_size() {
    if let Some((width, height)) = size_seen_here() {
        println!("{width}x{height}");
    }
}

/// Only right in a process younger than the display.
fn size_seen_here() -> Option<(u32, u32)> {
    let mode = CGDisplayCopyDisplayMode(CGMainDisplayID())?;
    let (w, h) = (CGDisplayMode::pixel_width(Some(&mode)), CGDisplayMode::pixel_height(Some(&mode)));
    (w > 0 && h > 0).then_some((w as u32, h as u32))
}

fn parse(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.trim().split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?)).filter(|(w, h)| *w > 0 && *h > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_reads_back_and_anything_else_is_no_size() {
        assert_eq!(parse("3024x1964\n"), Some((3024, 1964)));
        for text in ["", "\n", "3024", "3024x", "0x1964", "-1x5", "3024x1964x2"] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }
}
