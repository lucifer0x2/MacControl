//! Keeps a paste behind the text it is meant to paste. The viewer's text
//! travels apart from its input, so a Cmd-V pressed after Send could get here
//! first and paste what was on the clipboard before.

use macremote_proto::InputEvent;
use objc2_core_graphics::CGEventFlags;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How long input waits for a text: longer than the longest one takes at
/// 5 Mbps. Not for ever, because macOS may be asking the user something on
/// this screen before it lets the clipboard go on, and they need input to
/// answer.
pub const WAIT_AT_MOST: Duration = Duration::from_secs(5);

/// Texts the viewer has announced, and those that were dealt with.
#[derive(Default)]
pub struct Coming {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    announced: u64,
    /// Can be ahead of `announced`: the two come on different streams.
    arrived: u64,
    /// Texts up to this one are not waited for any more.
    given_up: u64,
    over: bool,
}

impl State {
    fn missing(&self) -> bool {
        !self.over && self.arrived.max(self.given_up) < self.announced
    }
}

impl Coming {
    pub fn announced(&self) {
        self.state.lock().unwrap().announced += 1;
    }

    pub fn arrived(&self) {
        self.state.lock().unwrap().arrived += 1;
        self.changed.notify_all();
    }

    /// The session is over: whoever waits need not any longer.
    pub fn end(&self) {
        self.state.lock().unwrap().over = true;
        self.changed.notify_all();
    }

    /// Blocks until every text announced so far is on the clipboard, or for
    /// `at_most`. Returns whether the session still goes on.
    pub fn wait(&self, at_most: Duration) -> bool {
        let state = self.state.lock().unwrap();
        let (mut state, _) = self.changed.wait_timeout_while(state, at_most, |state| state.missing()).unwrap();
        if state.missing() {
            state.given_up = state.announced;
        }
        !state.over
    }
}

/// Whether `event` may paste. Any key with Command counts: which one is Paste
/// depends on the keyboard layout and the app.
pub fn may_paste(event: &InputEvent) -> bool {
    matches!(event, InputEvent::Key { down: true, flags, .. } if *flags as u64 & CGEventFlags::MaskCommand.0 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(30);

    fn waiting(coming: &Arc<Coming>) -> std::thread::JoinHandle<bool> {
        let coming = coming.clone();
        let waiter = std::thread::spawn(move || coming.wait(LONG));
        std::thread::sleep(SHORT);
        waiter
    }

    #[test]
    fn a_paste_waits_for_the_text_announced_before_it() {
        let coming = Arc::new(Coming::default());
        assert!(coming.wait(LONG), "nothing is coming");
        coming.announced();
        coming.announced();
        let paste = waiting(&coming);
        coming.arrived();
        std::thread::sleep(SHORT);
        assert!(!paste.is_finished(), "the second is still to come");
        coming.arrived();
        assert!(paste.join().unwrap());
    }

    #[test]
    fn a_text_that_overtakes_its_announcement_is_not_waited_for() {
        let coming = Coming::default();
        coming.arrived();
        coming.announced();
        assert!(!coming.state.lock().unwrap().missing());
    }

    #[test]
    fn a_text_that_does_not_come_holds_input_up_once() {
        let coming = Coming::default();
        coming.announced();
        let started = Instant::now();
        assert!(coming.wait(SHORT), "the session goes on");
        assert!(started.elapsed() >= SHORT);
        assert!(!coming.state.lock().unwrap().missing());
        // It comes late; the next one is waited for all the same.
        coming.announced();
        coming.arrived();
        assert!(coming.state.lock().unwrap().missing());
    }

    #[test]
    fn the_end_of_the_session_ends_the_wait() {
        let coming = Arc::new(Coming::default());
        coming.announced();
        let paste = waiting(&coming);
        coming.end();
        assert!(!paste.join().unwrap());
    }

    #[test]
    fn only_pressing_a_key_with_command_may_paste() {
        let command = CGEventFlags::MaskCommand.0 as u32;
        let key = |down, flags| InputEvent::Key { code: 9, down, flags };
        assert!(may_paste(&key(true, command | 8)));
        assert!(!may_paste(&key(false, command)));
        assert!(!may_paste(&key(true, 0)));
        assert!(!may_paste(&InputEvent::Pointer { x: 0.0, y: 0.0, buttons: 1, clicks: 1 }));
    }
}
