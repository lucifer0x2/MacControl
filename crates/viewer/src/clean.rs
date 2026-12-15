//! Names and titles that come from the other Mac, made fit to stand next to our
//! own words. What they say is not checked, but they cannot break a line, hide
//! or turn around what stands beside them.

/// Lets a part have a direction of its own, left to right or right to left,
/// that ends with it.
const ISOLATE: char = '\u{2068}';
const END_ISOLATE: char = '\u{2069}';
const BETWEEN: &str = " — ";

/// The text on one line and without characters that only steer how text is laid
/// out. Those that join letters or emoji stay.
pub(crate) fn clean(text: &str) -> String {
    let one_line = |character: char| if is_break(character) { ' ' } else { character };
    let cleaned: String = text.chars().map(one_line).filter(|character| !steers(*character)).collect();
    cleaned.trim().to_string()
}

/// `clean`, and whatever direction it is written in, it changes nothing about
/// the sentence it is put into.
pub(crate) fn isolated(text: &str) -> String {
    format!("{ISOLATE}{}{END_ISOLATE}", clean(text))
}

/// A title made of these parts, each `isolated`. One that is empty is left out,
/// and so is one that says the same as the part before it.
pub(crate) fn joined(parts: &[&str]) -> String {
    let mut parts: Vec<_> = parts.iter().map(|part| clean(part)).filter(|part| !part.is_empty()).collect();
    parts.dedup();
    match parts.as_slice() {
        [only] => only.clone(),
        several => several.iter().map(|part| isolated(part)).collect::<Vec<_>>().join(BETWEEN),
    }
}

/// Tabs and the ends of lines and paragraphs.
fn is_break(character: char) -> bool {
    matches!(character, '\t'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Other control characters, and all that set a direction.
fn steers(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_text_in_any_script_is_left_alone() {
        // With letters in one piece and in several, and emoji made of several.
        let family = "👨\u{200d}👩\u{200d}👧";
        for text in [
            "Bản nháp số 2",
            "Ba\u{309}n nha\u{301}p",
            family,
            "🏴\u{e0067}\u{e0062}\u{e007f}",
            "שלום",
            "می\u{200c}خواهم",
        ] {
            assert_eq!(clean(text), text);
        }
    }

    #[test]
    fn it_stays_on_one_line() {
        assert_eq!(clean("a\nb\u{2028}c\u{2029}d\u{85}e\tf"), "a b c d e f");
        assert_eq!(clean(" a\u{0}b\u{7}\u{1b}[31m\u{9b}c\r\n"), "ab[31mc");
        assert_eq!(clean("\n\u{202e}\u{0}"), "");
    }

    #[test]
    fn nothing_is_left_that_turns_text_around() {
        let controls = ['\u{61c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}'];
        for control in controls.into_iter().chain('\u{2066}'..='\u{2069}') {
            assert_eq!(clean(&format!("a{control}b")), "ab", "{control:?}");
        }
    }

    #[test]
    fn each_part_of_a_title_keeps_its_direction_to_itself() {
        assert_eq!(
            joined(&["Draft", "TextEdit", "studio"]),
            "\u{2068}Draft\u{2069} — \u{2068}TextEdit\u{2069} — \u{2068}studio\u{2069}"
        );
        // Neither ends the part before its time nor leaves one open.
        let title = joined(&["\u{2069}\u{202e}שלום\u{2068}", "TextEdit"]);
        assert_eq!(title, "\u{2068}שלום\u{2069} — \u{2068}TextEdit\u{2069}");
    }

    #[test]
    fn nothing_is_said_twice_or_left_blank() {
        assert_eq!(joined(&["Calculator", "Calculator\u{200f}", "studio"]), joined(&["Calculator", "studio"]));
        assert_eq!(joined(&["", "TextEdit", "\u{202e} "]), "TextEdit");
        assert_eq!(joined(&["", ""]), "");
    }
}
