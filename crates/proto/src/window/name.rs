//! The name of an app or a window: short enough to send, and not for logs.

use std::fmt;

/// In bytes of UTF-8.
pub const MAX_NAME_LEN: usize = 256;

/// Text of at most `MAX_NAME_LEN` bytes. Printed with `Debug` it gives away
/// only its length; `as_str` is for showing it to the user.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Name(String);

impl Name {
    /// Cut at the last whole character that fits.
    pub fn new(text: &str) -> Name {
        let mut end = text.len().min(MAX_NAME_LEN);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Name(text[..end].to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Name({} bytes)", self.0.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_is_cut_at_a_character() {
        assert_eq!(Name::new("Bản nháp").as_str(), "Bản nháp");
        assert_eq!(Name::new("").as_str(), "");
        assert_eq!(Name::new(&"a".repeat(300)).as_str(), "a".repeat(256));
        // Three bytes each: the 86th would end at byte 258.
        assert_eq!(Name::new(&"ả".repeat(100)).as_str(), "ả".repeat(85));
        // Exactly full, and one byte too far into a character of four.
        assert_eq!(Name::new(&"🙂".repeat(64)).as_str(), "🙂".repeat(64));
        assert_eq!(Name::new(&format!("a{}", "🙂".repeat(64))).as_str(), format!("a{}", "🙂".repeat(63)));
    }

    #[test]
    fn a_name_is_not_printed() {
        assert_eq!(format!("{:?}", Name::new("Tax return")), "Name(10 bytes)");
    }
}
