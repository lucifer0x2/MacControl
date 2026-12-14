//! One pasteboard: what it holds, and whether somebody else changed it.

use macremote_proto::MAX_CLIPBOARD_LEN;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::sel;
use objc2_app_kit::{NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardTypeString};
use objc2_foundation::{NSInteger, NSString};

/// Names a pasteboard to use instead of the general one, for trying this out
/// without touching what the user has copied.
const NAME_VARIABLE: &str = "MACREMOTE_PASTEBOARD";
/// Password managers mark what they copy with these; see nspasteboard.org.
const NOT_TO_BE_KEPT: [&str; 2] = ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Text(String),
    /// Empty, or something other than text.
    Nothing,
    TooLong,
    /// The user told macOS that this app may not read it.
    Denied,
}

pub struct Board {
    inner: Retained<NSPasteboard>,
    /// The change count this side has dealt with.
    seen: NSInteger,
}

impl Board {
    /// The general pasteboard, the one Copy and Paste use.
    pub fn open() -> Board {
        match std::env::var(NAME_VARIABLE) {
            Ok(name) => Board::named(&name),
            Err(_) => Board::new(NSPasteboard::generalPasteboard()),
        }
    }

    pub fn named(name: &str) -> Board {
        Board::new(NSPasteboard::pasteboardWithName(&NSString::from_str(name)))
    }

    pub fn new(inner: Retained<NSPasteboard>) -> Board {
        let seen = inner.changeCount();
        Board { inner, seen }
    }

    pub fn read(&self) -> Held {
        if self.denied() {
            return Held::Denied;
        }
        // SAFETY: reading a constant.
        match self.inner.stringForType(unsafe { NSPasteboardTypeString }) {
            Some(text) if text.len() > MAX_CLIPBOARD_LEN => Held::TooLong,
            Some(text) if !text.is_empty() => Held::Text(text.to_string()),
            _ => Held::Nothing,
        }
    }

    /// Replaces what is there. `changed` does not report this.
    pub fn write(&mut self, text: &str) -> bool {
        self.inner.clearContents();
        // SAFETY: reading a constant.
        let written = self.inner.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
        self.seen = self.inner.changeCount();
        written
    }

    /// Whether something was copied since the last call or `write`.
    pub fn changed(&mut self) -> bool {
        let now = self.inner.changeCount();
        std::mem::replace(&mut self.seen, now) != now
    }

    /// What somebody copied since the last call, `changed` or `write`, if it
    /// may leave this Mac without the user sending it themself.
    pub fn copied(&mut self) -> Option<Held> {
        self.copied_with(Board::read)
    }

    /// `read` can take as long as the user takes to answer macOS, and gives
    /// what is there by then: perhaps a password, copied after the first look
    /// at the marks. What replaced the rest is left for the next call.
    fn copied_with(&mut self, read: impl FnOnce(&Board) -> Held) -> Option<Held> {
        if !self.changed() || self.concealed() {
            return None;
        }
        let held = read(self);
        let same = self.inner.changeCount() == self.seen && !self.concealed();
        same.then_some(held)
    }

    /// Whether what is there was marked as a password or the like.
    fn concealed(&self) -> bool {
        let Some(types) = self.inner.types() else { return false };
        types.iter().any(|kind| NOT_TO_BE_KEPT.contains(&kind.to_string().as_str()))
    }

    fn denied(&self) -> bool {
        // macOS has this since 15.4.
        self.inner.respondsToSelector(sel!(accessBehavior))
            && self.inner.accessBehavior() == NSPasteboardAccessBehavior::AlwaysDeny
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A pasteboard nobody else uses, and a second view of it.
    pub fn private() -> (Board, Board) {
        let inner = NSPasteboard::pasteboardWithUniqueName();
        (Board::new(inner.clone()), Board::new(inner))
    }

    pub fn mark_concealed(board: &Board) {
        let kind = NSString::from_str(NOT_TO_BE_KEPT[0]);
        assert!(board.inner.setString_forType(&NSString::from_str(""), &kind));
    }

    #[test]
    fn text_is_written_and_read_back() {
        let (mut board, _) = private();
        assert_eq!(board.read(), Held::Nothing);
        let text = "Xin chào — 你好 🙂\nsecond line";
        assert!(board.write(text));
        assert_eq!(board.read(), Held::Text(text.to_string()));
        assert!(board.write(&"a".repeat(MAX_CLIPBOARD_LEN)));
        assert!(matches!(board.read(), Held::Text(text) if text.len() == MAX_CLIPBOARD_LEN));
        assert!(board.write(&"a".repeat(MAX_CLIPBOARD_LEN + 1)));
        assert_eq!(board.read(), Held::TooLong);
    }

    #[test]
    fn only_what_others_copy_is_a_change() {
        let (mut ours, mut theirs) = private();
        assert!(!ours.changed());
        ours.write("ours");
        assert!(!ours.changed());
        theirs.write("theirs");
        assert!(ours.changed());
        assert!(!ours.changed(), "reported once");
    }

    #[test]
    fn what_is_copied_during_a_read_is_looked_at_anew() {
        let (mut ours, mut theirs) = private();
        theirs.write("first");
        let replaced = ours.copied_with(|board| {
            theirs.write("second");
            board.read()
        });
        assert_eq!(replaced, None);
        assert_eq!(ours.copied(), Some(Held::Text("second".into())));
        assert_eq!(ours.copied(), None, "told once");
    }

    #[test]
    fn a_password_copied_or_marked_during_a_read_is_not_given_away() {
        let (mut ours, mut theirs) = private();
        theirs.write("harmless");
        let replaced = ours.copied_with(|board| {
            theirs.write("hunter2");
            mark_concealed(&theirs);
            board.read()
        });
        assert_eq!(replaced, None);
        assert_eq!(ours.copied(), None);
        theirs.write("hunter3");
        let marked_late = ours.copied_with(|board| {
            let held = board.read();
            mark_concealed(&theirs);
            held
        });
        assert_eq!(marked_late, None);
        assert_eq!(ours.copied(), None);
    }

    #[test]
    fn a_password_is_recognised_by_its_mark() {
        let (mut board, _) = private();
        board.write("hunter2");
        assert!(!board.concealed());
        mark_concealed(&board);
        assert!(board.concealed());
    }
}
