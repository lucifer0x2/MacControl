//! Asking ScreenCaptureKit what can be captured.

use super::{problem, REPLY_TIMEOUT};
use crate::stage::Problem;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_foundation::NSError;
use objc2_screen_capture_kit::SCShareableContent;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const DISPLAY_WAIT: Duration = Duration::from_secs(5);

/// Moves an Objective-C reference from a completion handler to the waiting thread.
struct Handoff<T>(T);
// SAFETY: the value is only touched by the receiving thread after the hand-over.
unsafe impl<T> Send for Handoff<T> {}

/// While the display sleeps ScreenCaptureKit lists no display at all, and after
/// a wake-up it takes a moment to come back, so ask a few times.
pub fn with_a_display() -> Result<Retained<SCShareableContent>, Problem> {
    let deadline = Instant::now() + DISPLAY_WAIT;
    loop {
        let content = shareable()?;
        // SAFETY: plain property read.
        if unsafe { content.displays() }.count() > 0 {
            return Ok(content);
        }
        if Instant::now() >= deadline {
            return Err(Problem::Failed("ScreenCaptureKit reports no display (is it asleep?)".into()));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// The numbers of an app's windows on screen. Without the Screen Recording
/// grant macOS would ask the user for it, so look first.
pub fn window_numbers(pid: i32) -> Result<Vec<u32>, String> {
    let content = shareable().map_err(|problem| problem.to_string())?;
    // SAFETY: plain property reads.
    let windows = unsafe { content.windows() };
    let numbers = windows.iter().filter_map(|window| unsafe {
        let owner = window.owningApplication()?;
        (owner.processID() == pid && window.isOnScreen()).then(|| window.windowID())
    });
    Ok(numbers.collect())
}

/// Windows on and off the screen, and displays. Only with the Screen Recording
/// grant, see `window_numbers`.
pub fn shareable() -> Result<Retained<SCShareableContent>, Problem> {
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        // SAFETY: both pointers are valid for the duration of the handler or null.
        let reply = unsafe {
            match Retained::retain(content) {
                Some(content) => Ok(Handoff(content)),
                None => Err(error
                    .as_ref()
                    .map_or(Problem::Failed("no shareable content".into()), |e| problem("shareable content", e))),
            }
        };
        let _ = tx.send(reply);
    });
    // SAFETY: the block is copied by the callee.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&done) };
    match rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(Ok(content)) => Ok(content.0),
        Ok(Err(problem)) => Err(problem),
        Err(_) => Err(Problem::Failed("ScreenCaptureKit did not answer".into())),
    }
}
