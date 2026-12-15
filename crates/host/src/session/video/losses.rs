//! What is done about frames the viewer missed. Called on the reader thread.

use super::{Outgoing, Video, VideoMode};
use std::sync::atomic::{Ordering::Relaxed, Ordering::SeqCst};

/// A key or recovery frame is sent again as a whole only if it left this long
/// ago: before that, the viewer's request most likely crossed it on the way.
const RESEND_RESTART_AFTER_MS: u64 = 60;

impl Video {
    /// The viewer asked for fragments again.
    pub fn resend(&self, frame: u32, fragments: &[u16]) {
        let again = self.shipping.sent.lock().unwrap().fragments(frame, fragments);
        if !again.is_empty() && self.shipping.may_repeat(again.len()) {
            self.counters.fragments_resent.fetch_add(again.len() as u64, Relaxed);
            self.queue.push_urgent(Outgoing::Fragments { of: self.shipping.clone(), fragments: again });
        }
    }

    /// The encoder's token for a frame the viewer confirmed.
    pub fn confirmed(&self, frame: u32) -> Option<i64> {
        self.shipping.sent.lock().unwrap().token(frame)
    }

    /// The viewer needs a key or recovery frame numbered `from` or above.
    /// Returns whether the encoder has to make one: not when one is already
    /// on its way, and one that left a while ago is sent again instead.
    pub fn needs_recovery(&self, from: u32) -> bool {
        let last_restart = self.last_restart.load(SeqCst);
        if last_restart < 0 {
            return false; // nothing was encoded yet, and the first frame is a key frame
        }
        if self.mode == VideoMode::FrameStreams {
            return self.skip_ahead(from, last_restart as u32);
        }
        if last_restart < from as i64 {
            self.counters.recoveries.fetch_add(1, Relaxed);
            return true;
        }
        let now_ms = self.epoch.elapsed().as_millis() as u64;
        let restart = self.shipping.sent.lock().unwrap().restart_from(from);
        if let Some((number, sent_ms)) = restart {
            if now_ms.saturating_sub(sent_ms) >= RESEND_RESTART_AFTER_MS {
                self.resend(number, &[]);
            }
        }
        false
    }

    /// With a stream per frame, where the transport does the resending: the
    /// frames the viewer no longer waits for stop being sent, those in the
    /// queue and those on their way, so that the frame it does wait for
    /// finds the path free. Returns whether the encoder has to make that frame.
    fn skip_ahead(&self, from: u32, last_restart: u32) -> bool {
        let wanted = last_restart < from;
        if wanted {
            // From here on delta frames are held back, see `on_encoded`.
            self.awaiting_restart.store(true, SeqCst);
            self.counters.recoveries.fetch_add(1, Relaxed);
        }
        // Everything before the key or recovery frame that is on its way, or
        // everything so far when that frame is still to be made.
        let below = if wanted { self.next_number.load(Relaxed) } else { last_restart };
        self.shipping.lane.abandon_below(below as u64);
        let stale = |item: &Outgoing| matches!(item, Outgoing::Frame { info, .. } if info.number < below);
        self.shipping.unsent.fetch_add(self.discard(stale) as u64, Relaxed);
        wanted
    }
}
