//! The clipboard in a session that is only about a window. Both sides use
//! pasteboards of their own, never the user's.

use crate::support::{until, Rig, Setup, A_WHILE, LETTER};
use macremote_host::session::VideoMode;
use macremote_host::stage::Stage as _;
use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

struct Board(Retained<NSPasteboard>);

impl Board {
    fn named(name: &str) -> Board {
        Board(NSPasteboard::pasteboardWithName(&NSString::from_str(name)))
    }

    fn copy(&self, text: &str) {
        self.0.clearContents();
        // SAFETY: reading a constant.
        assert!(self.0.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }));
    }

    fn holds(&self, text: &str) -> bool {
        // SAFETY: reading a constant.
        self.0.stringForType(unsafe { NSPasteboardTypeString }).is_some_and(|held| held.to_string() == text)
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        self.0.clearContents();
    }
}

/// There and back again.
fn goes_both_ways(rig: &Rig, here: &Board, there: &Board, what: &str) {
    let (mine, theirs) = (format!("from the viewer, {what}"), format!("from the host, {what}"));
    here.copy(&mine);
    rig.link.send_clipboard();
    until("the text gets to the host", || there.holds(&mine));
    there.copy(&theirs);
    rig.link.fetch_clipboard();
    until("the text gets to the viewer", || here.holds(&theirs));
}

/// One test and not one for each mode, as this process has one pasteboard for
/// all its viewers, and the text goes the same way in each.
#[test]
fn the_clipboard_works_beside_a_window_and_not_behind_a_lock() {
    let rig = Rig::connected(Setup::fake(VideoMode::FrameStreams), false);
    let here = Board::named(&std::env::var("MACREMOTE_PASTEBOARD").expect("set for every test here"));
    let there = Board::named(&rig.machine.pasteboard().expect("the made-up Mac has one of its own"));
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    goes_both_ways(&rig, &here, &there, "beside a window");

    rig.lock(true);
    there.copy("nobody's business");
    here.copy("nor is this");
    rig.link.send_clipboard();
    rig.link.fetch_clipboard();
    std::thread::sleep(A_WHILE);
    assert!(there.holds("nobody's business") && here.holds("nor is this"), "nothing goes past the lock");
    rig.lock(false);
    goes_both_ways(&rig, &here, &there, "after the unlock");

    rig.pause();
    here.copy("during a break");
    rig.link.send_clipboard();
    std::thread::sleep(A_WHILE);
    assert!(!there.holds("during a break"));
    rig.resume();
    goes_both_ways(&rig, &here, &there, "after a break");
    rig.no_desktop_ever("whatever was copied");
    rig.end();
}
