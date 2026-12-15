//! Keeps a paste behind the text it is meant to paste. The viewer's text
//! travels apart from its input, so a Cmd-V pressed after Send could get here
//! first and paste what was on the clipboard before.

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

/// Both sides count the texts in the order they were sent, from 1.
#[derive(Default)]
struct State {
    announced: u64,
    /// Can be ahead of `announced`: the two come on different streams.
    received: u64,
    /// The last one that was dealt with.
    done: u64,
    /// Texts up to this one are not waited for any more.
    given_up: u64,
    /// Texts up to this one were sent before a pause, however late they come.
    stale: u64,
    paused: bool,
    over: bool,
}

impl State {
    fn missing(&self) -> bool {
        !self.over && self.done.max(self.given_up) < self.announced
    }
}

impl Coming {
    pub fn announced(&self) {
        self.state.lock().unwrap().announced += 1;
    }

    /// The next text has been received. Returns its number if it may go on the
    /// clipboard, for `done`.
    pub fn received(&self) -> Option<u64> {
        let mut state = self.state.lock().unwrap();
        state.received += 1;
        (!state.paused && state.received > state.stale).then_some(state.received)
    }

    /// The text of this number is on the clipboard, or will never be.
    pub fn done(&self, number: u64) {
        let mut state = self.state.lock().unwrap();
        state.done = state.done.max(number);
        self.changed.notify_all();
    }

    /// Nobody waits any longer for what was announced, and what is received
    /// before `resume` is not wanted.
    pub fn pause(&self) {
        let mut state = self.state.lock().unwrap();
        state.paused = true;
        state.given_up = state.announced;
        self.changed.notify_all();
    }

    /// Only texts announced from now on are wanted.
    pub fn resume(&self) {
        let mut state = self.state.lock().unwrap();
        state.paused = false;
        state.stale = state.announced;
        state.given_up = state.announced;
    }

    /// Keeps `received` from going on for as long as what it returns lives.
    #[cfg(test)]
    pub fn hold_up(&self) -> impl Sized + '_ {
        self.state.lock().unwrap()
    }

    /// The session is over: whoever waits need not any longer.
    pub fn end(&self) {
        self.state.lock().unwrap().over = true;
        self.changed.notify_all();
    }

    /// Has `wait` look again whether it is still wanted.
    pub fn nudge(&self) {
        // Held, so that nobody is between looking and waiting.
        let _state = self.state.lock().unwrap();
        self.changed.notify_all();
    }

    /// Blocks until every text announced so far is on the clipboard, or for
    /// `at_most`, or until it is no longer `wanted`. Returns whether the session
    /// still goes on.
    pub fn wait(&self, at_most: Duration, wanted: impl Fn() -> bool) -> bool {
        let state = self.state.lock().unwrap();
        let waits = |state: &mut State| state.missing() && wanted();
        let (mut state, _) = self.changed.wait_timeout_while(state, at_most, waits).unwrap();
        // Whoever wants to paste next still waits for a text that nobody waited
        // for to the end.
        if state.missing() && wanted() {
            state.given_up = state.announced;
        }
        !state.over
    }
}

/// Whether pressing a key with these modifiers may paste. Any key with Command
/// counts: which one is Paste depends on the keyboard layout and the app.
pub fn may_paste(down: bool, flags: u32) -> bool {
    down && flags as u64 & CGEventFlags::MaskCommand.0 != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::Arc;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(30);

    fn waiting(coming: &Arc<Coming>) -> std::thread::JoinHandle<bool> {
        let coming = coming.clone();
        let waiter = std::thread::spawn(move || coming.wait(LONG, || true));
        std::thread::sleep(SHORT);
        waiter
    }

    /// The next text comes and goes on the clipboard at once.
    fn arrive(coming: &Coming) {
        coming.done(coming.received().expect("wanted"));
    }

    #[test]
    fn a_paste_waits_for_the_text_announced_before_it() {
        let coming = Arc::new(Coming::default());
        assert!(coming.wait(LONG, || true), "nothing is coming");
        coming.announced();
        coming.announced();
        let paste = waiting(&coming);
        arrive(&coming);
        std::thread::sleep(SHORT);
        assert!(!paste.is_finished(), "the second is still to come");
        arrive(&coming);
        assert!(paste.join().unwrap());
    }

    #[test]
    fn a_text_that_overtakes_its_announcement_is_not_waited_for() {
        let coming = Coming::default();
        arrive(&coming);
        coming.announced();
        assert!(!coming.state.lock().unwrap().missing());
    }

    #[test]
    fn a_text_that_does_not_come_holds_input_up_once() {
        let coming = Coming::default();
        coming.announced();
        let started = Instant::now();
        assert!(coming.wait(SHORT, || true), "the session goes on");
        assert!(started.elapsed() >= SHORT);
        assert!(!coming.state.lock().unwrap().missing());
        // It comes late; the next one is waited for all the same.
        coming.announced();
        arrive(&coming);
        assert!(coming.state.lock().unwrap().missing());
    }

    #[test]
    fn a_text_from_before_a_pause_is_not_wanted_however_late_it_comes() {
        let coming = Coming::default();
        for _ in 0..3 {
            coming.announced();
        }
        assert_eq!(coming.received(), Some(1));
        coming.pause();
        assert_eq!(coming.received(), None, "during the pause");
        coming.resume();
        assert_eq!(coming.received(), None, "after it");
        // One that overtakes its announcement is still the fourth.
        assert_eq!(coming.received(), Some(4));
        coming.announced();
        assert!(coming.state.lock().unwrap().missing(), "only this one is waited for");
        coming.done(4);
        assert!(!coming.state.lock().unwrap().missing());
    }

    #[test]
    fn a_pause_ends_the_wait_but_not_the_session() {
        let coming = Arc::new(Coming::default());
        coming.announced();
        let paste = waiting(&coming);
        coming.pause();
        assert!(paste.join().unwrap());
    }

    #[test]
    fn a_paste_that_is_not_wanted_any_more_leaves_the_text_to_the_next_one() {
        let coming = Arc::new(Coming::default());
        coming.announced();
        let wanted = Arc::new(AtomicBool::new(true));
        let paste = {
            let (coming, wanted) = (coming.clone(), wanted.clone());
            std::thread::spawn(move || coming.wait(LONG, || wanted.load(SeqCst)))
        };
        std::thread::sleep(SHORT);
        coming.nudge();
        std::thread::sleep(SHORT);
        assert!(!paste.is_finished(), "it is still wanted");
        wanted.store(false, SeqCst);
        coming.nudge();
        assert!(paste.join().unwrap());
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
        assert!(may_paste(true, command | 8));
        assert!(!may_paste(false, command));
        assert!(!may_paste(true, 0));
    }
}
