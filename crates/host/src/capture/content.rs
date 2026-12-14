//! Asking ScreenCaptureKit what can be captured.

use super::REPLY_TIMEOUT;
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
pub fn with_a_display() -> Result<Retained<SCShareableContent>, String> {
    let deadline = Instant::now() + DISPLAY_WAIT;
    loop {
        let content = shareable()?;
        // SAFETY: plain property read.
        if unsafe { content.displays() }.count() > 0 {
            return Ok(content);
        }
        if Instant::now() >= deadline {
            return Err("ScreenCaptureKit reports no display (is it asleep?)".into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn shareable() -> Result<Retained<SCShareableContent>, String> {
    let (tx, rx) = mpsc::channel();
    let done = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        // SAFETY: both pointers are valid for the duration of the handler or null.
        let reply = unsafe {
            match Retained::retain(content) {
                Some(content) => Ok(Handoff(content)),
                None => Err(error.as_ref().map_or("no content".to_string(), |e| e.localizedDescription().to_string())),
            }
        };
        let _ = tx.send(reply);
    });
    // SAFETY: the block is copied by the callee.
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&done) };
    match rx.recv_timeout(REPLY_TIMEOUT) {
        Ok(Ok(content)) => Ok(content.0),
        Ok(Err(error)) => Err(format!("shareable content: {error}")),
        Err(_) => Err("ScreenCaptureKit did not answer".into()),
    }
}
