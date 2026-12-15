//! The main display: which one it is and how large.
//!
//! When a Mac's only lit display goes to sleep, macOS puts a virtual display
//! with a new ID in its place and takes it away again when the real one wakes.
//! A process that was running by then sees the new ID, but
//! `CGDisplayCopyDisplayMode` gives it nothing for a display that appeared
//! after its own start; a process started later reads it without trouble. The
//! host runs for days, so it leaves the reading to a fresh copy of itself.
//!
//! Only `macremote-host` can do that. A copy of any other program that uses this
//! library, such as one that tests a session, would not print a size but start
//! its own work once more; there the size is read in place.

use crate::log;
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayIsAsleep, CGDisplayMode, CGMainDisplayID};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// The command under which this program prints the size and exits.
pub const SIZE_COMMAND: &str = "display-size";

/// Whether a copy of this program prints the size when asked for `SIZE_COMMAND`.
static ANSWERS: AtomicBool = AtomicBool::new(false);

/// Says that this program is the one that handles `SIZE_COMMAND`.
pub fn this_program_answers() {
    ANSWERS.store(true, SeqCst);
}

/// Changes when another display becomes the main one.
pub fn main_id() -> u32 {
    CGMainDisplayID()
}

/// Pixel size of the main display's current mode, as a new process sees it.
pub fn size() -> Option<(u32, u32)> {
    if !ANSWERS.load(SeqCst) {
        return size_seen_here();
    }
    let asked = std::env::current_exe()
        .and_then(|program| Command::new(program).arg(SIZE_COMMAND).stdin(Stdio::null()).output())
        .map_err(|error| log::warn(&format!("cannot run {SIZE_COMMAND}: {error}")));
    match asked {
        Ok(output) => parse(&String::from_utf8_lossy(&output.stdout)),
        Err(()) => size_seen_here(),
    }
}

/// Whether there is a display that is not asleep.
pub fn awake() -> bool {
    !CGDisplayIsAsleep(main_id()) && size().is_some()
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
