//! Which Command shortcuts stay on this Mac. All others are the host's.

use macremote_proto::WindowEvent;

// As in `NSEventModifierFlags`.
const CAPS_LOCK: u32 = 1 << 16;
pub(super) const SHIFT: u32 = 1 << 17;
pub(super) const CONTROL: u32 = 1 << 18;
pub(super) const OPTION: u32 = 1 << 19;
pub(super) const COMMAND: u32 = 1 << 20;
const FUNCTION: u32 = 1 << 23;

/// Virtual keycodes of keys that have no character.
pub(super) const COMMAND_KEY: u16 = 55;
const W_KEY: u16 = 13;

/// Quitting, hiding, minimizing and changing the window act on the local one.
/// `character` is what the key gives together with Command alone, so that it is
/// the one printed on the key in any keyboard layout.
pub(super) fn stays_here(character: Option<char>, flags: u32) -> bool {
    let held = flags & (SHIFT | CONTROL | OPTION | COMMAND);
    if held & COMMAND == 0 {
        return false;
    }
    match character.map(|character| character.to_ascii_lowercase()) {
        // With more modifiers it locks the screen or logs the user out. That is
        // never meant for the other Mac while a single window is in use.
        Some('q') => true,
        Some('h') => held == COMMAND || held == COMMAND | OPTION,
        Some('m') => held == COMMAND,
        // With Shift the windows are gone through backwards.
        Some('`') => held & !SHIFT == COMMAND,
        _ => false,
    }
}

/// Whether a modifier key is down now that `flags` have changed, or `None` for
/// any other key. The flags also tell the left one of a pair from the right one,
/// unless the keyboard is a made-up one that does not say.
pub(crate) fn modifier_is_down(code: u16, flags: u32) -> Option<bool> {
    let (flag, this, other) = match code {
        56 => (SHIFT, 0x02, 0x04),
        60 => (SHIFT, 0x04, 0x02),
        59 => (CONTROL, 0x01, 0x2000),
        62 => (CONTROL, 0x2000, 0x01),
        58 => (OPTION, 0x20, 0x40),
        61 => (OPTION, 0x40, 0x20),
        55 => (COMMAND, 0x08, 0x10),
        54 => (COMMAND, 0x10, 0x08),
        57 => (CAPS_LOCK, 0, 0),
        63 => (FUNCTION, 0, 0),
        _ => return None,
    };
    Some(flags & flag != 0 && (flags & this != 0 || flags & other == 0))
}

/// What closes the window on the other Mac, for the menu: there is no message
/// for it, it is the shortcut there as well.
pub(super) fn close_shortcut() -> [WindowEvent; 4] {
    let key = |code, down, flags| WindowEvent::Key { code, down, flags };
    [key(COMMAND_KEY, true, COMMAND), key(W_KEY, true, COMMAND), key(W_KEY, false, COMMAND), key(COMMAND_KEY, false, 0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_shortcuts_stay_here_whatever_the_caps_lock() {
        for extra in [0, CAPS_LOCK, FUNCTION] {
            for character in ['q', 'h', 'm', '`', 'Q', 'H'] {
                assert!(stays_here(Some(character), COMMAND | extra), "{character}");
            }
            assert!(stays_here(Some('h'), COMMAND | OPTION | extra));
            assert!(stays_here(Some('`'), COMMAND | SHIFT | extra));
        }
    }

    #[test]
    fn command_q_never_reaches_the_host_with_more_modifiers_either() {
        for more in [SHIFT, CONTROL, OPTION, SHIFT | OPTION, SHIFT | CONTROL | OPTION] {
            assert!(stays_here(Some('q'), COMMAND | more));
        }
    }

    #[test]
    fn everything_else_goes_to_the_host() {
        for character in ['w', 's', 'c', 'v', 'z', ',', ' ', '1'] {
            assert!(!stays_here(Some(character), COMMAND), "{character}");
        }
        assert!(!stays_here(Some('h'), COMMAND | SHIFT), "the home folder in Finder");
        assert!(!stays_here(Some('m'), COMMAND | OPTION));
        assert!(!stays_here(Some('`'), COMMAND | CONTROL));
        assert!(!stays_here(None, COMMAND));
        for flags in [0, SHIFT, CONTROL, OPTION, CONTROL | OPTION] {
            assert!(!stays_here(Some('q'), flags), "only with Command");
        }
    }

    #[test]
    fn of_two_shift_keys_each_comes_up_by_itself() {
        assert_eq!(modifier_is_down(56, SHIFT | 0x02), Some(true));
        assert_eq!(modifier_is_down(60, SHIFT | 0x06), Some(true));
        assert_eq!(modifier_is_down(56, SHIFT | 0x04), Some(false), "the right one is still down");
        assert_eq!(modifier_is_down(60, 0), Some(false));
        assert_eq!(modifier_is_down(56, SHIFT), Some(true), "a keyboard that does not tell them apart");
        assert_eq!(modifier_is_down(57, CAPS_LOCK), Some(true));
        assert_eq!(modifier_is_down(0, SHIFT), None);
    }

    #[test]
    fn the_menus_shortcut_leaves_no_key_down() {
        let mut down = Vec::new();
        for event in close_shortcut() {
            match event {
                WindowEvent::Key { code, down: true, .. } => down.push(code),
                WindowEvent::Key { code, .. } => assert_eq!(down.pop(), Some(code)),
                _ => panic!("only keys"),
            }
        }
        assert!(down.is_empty());
    }
}
