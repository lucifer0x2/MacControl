use super::*;

const SHIFT: usize = NSEventModifierFlags::Shift.0;
const CONTROL: usize = NSEventModifierFlags::Control.0;
const OPTION: usize = NSEventModifierFlags::Option.0;
const COMMAND: usize = NSEventModifierFlags::Command.0;
const CAPS_LOCK: usize = NSEventModifierFlags::CapsLock.0;
const FUNCTION: usize = NSEventModifierFlags::Function.0;

/// Left key, right key, their common flag, and the bit of each.
const PAIRS: [(u16, u16, usize, usize, usize); 4] = [
    (56, 60, SHIFT, 0x02, 0x04),
    (59, 62, CONTROL, 0x01, 0x2000),
    (58, 61, OPTION, 0x20, 0x40),
    (55, 54, COMMAND, 0x08, 0x10),
];

/// What the host gets when `code` is reported with these flags.
fn sent(code: u16, flags: usize) -> Option<(u16, bool, usize)> {
    match modifier_change(code, NSEventModifierFlags(flags))? {
        InputEvent::Key { code, down, flags } => Some((code, down, flags as usize)),
        _ => panic!("a key"),
    }
}

#[test]
fn each_key_of_a_pair_goes_down_and_up_by_itself() {
    for (left, right, flag, left_bit, right_bit) in PAIRS {
        assert_eq!(sent(left, flag | left_bit), Some((left, true, flag)));
        assert_eq!(sent(right, flag | left_bit | right_bit), Some((right, true, flag)));
        assert_eq!(sent(left, flag | right_bit), Some((left, false, flag)), "the right one holds the modifier");
        assert_eq!(sent(right, 0), Some((right, false, 0)));
        // And the other way round.
        assert_eq!(sent(right, flag | left_bit), Some((right, false, flag)));
    }
}

#[test]
fn a_modifier_key_alone_follows_its_flag_as_ever() {
    for (left, right, flag, left_bit, right_bit) in PAIRS {
        for (code, bit) in [(left, left_bit), (right, right_bit)] {
            for others in [0, CAPS_LOCK, (SHIFT | CONTROL | OPTION | COMMAND) & !flag] {
                assert_eq!(sent(code, flag | bit | others), Some((code, true, flag | others)));
                assert_eq!(
                    sent(code, flag | others),
                    Some((code, true, flag | others)),
                    "a keyboard without those bits"
                );
                assert_eq!(sent(code, others), Some((code, false, others)));
            }
        }
    }
    assert_eq!(sent(63, FUNCTION), Some((63, true, FUNCTION)));
    assert_eq!(sent(63, 0), Some((63, false, 0)));
}

#[test]
fn caps_lock_is_down_while_it_is_on() {
    for shift in [0, SHIFT | 0x02, SHIFT | 0x04] {
        let seen = shift & SHIFT;
        assert_eq!(sent(57, CAPS_LOCK | shift), Some((57, true, CAPS_LOCK | seen)));
        assert_eq!(sent(57, shift), Some((57, false, seen)));
    }
}

#[test]
fn other_keys_are_no_modifiers() {
    for code in [0, 36, 53] {
        assert_eq!(sent(code, SHIFT | 0x02), None);
    }
}
