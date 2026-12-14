//! The lock screen of the console session: whether it is up, and putting it up.

use crate::{cf, log};
use objc2_core_foundation::CFString;
use objc2_core_graphics::CGSessionCopyCurrentDictionary;
use std::time::{Duration, Instant};

/// How long the screen may take to lock.
const LOCK_WAIT: Duration = Duration::from_secs(3);
const LOCK_LOOK: Duration = Duration::from_millis(50);
/// What locks the screen at once. Neither is documented: macOS has no public
/// call for it. The shortcut Control-Command-Q would need an event that depends
/// on the keyboard layout and on the user not having changed it.
const LOGIN_FRAMEWORK: &std::ffi::CStr = c"/System/Library/PrivateFrameworks/login.framework/login";
const LOCK_FUNCTION: &std::ffi::CStr = c"SACLockScreenImmediate";

/// Whether the screen of this login session is locked. `false` when the process
/// has no window-server session (for example when started over ssh).
pub fn is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return false };
    let key = CFString::from_static_str("CGSSessionScreenIsLocked");
    // SAFETY: the window server stores this key as a boolean.
    unsafe { cf::get_bool(&session, &*key) }.unwrap_or(false)
}

/// Brings `locked` up to date. Returns whether that changed it.
pub fn changed(locked: &mut bool) -> bool {
    let now = is_locked();
    if now != *locked {
        log::info(&format!("screen {}", if now { "locked" } else { "unlocked" }));
    }
    std::mem::replace(locked, now) != now
}

/// Locks the screen and waits until it is. Returns whether it is.
pub fn lock_screen() -> bool {
    lock_with(ask_to_lock, is_locked, LOCK_WAIT)
}

/// What macOS says to the request is not enough: only a screen that is seen to
/// be locked counts.
fn lock_with(ask: impl FnOnce() -> Result<(), String>, locked: impl Fn() -> bool, wait: Duration) -> bool {
    if locked() {
        return true;
    }
    if let Err(problem) = ask() {
        log::warn(&format!("cannot lock the screen: {problem}"));
        return false;
    }
    let deadline = Instant::now() + wait;
    while !locked() {
        if Instant::now() >= deadline {
            log::warn("asked macOS to lock the screen, but it did not lock");
            return false;
        }
        std::thread::sleep(LOCK_LOOK.min(wait));
    }
    true
}

fn ask_to_lock() -> Result<(), String> {
    let lock = lock_function().ok_or("this macOS does not have the function for it")?;
    // SAFETY: the function takes nothing and returns a status.
    match unsafe { lock() } {
        0 => Ok(()),
        status => Err(format!("macOS refused with status {status}")),
    }
}

fn lock_function() -> Option<unsafe extern "C" fn() -> libc::c_int> {
    // SAFETY: both strings end in a null byte, and the library is never closed,
    // so the function stays where it is. Its type is the one it is used with
    // by others, as there is no header.
    unsafe {
        let library = libc::dlopen(LOGIN_FRAMEWORK.as_ptr(), libc::RTLD_LAZY);
        let function = if library.is_null() { library } else { libc::dlsym(library, LOCK_FUNCTION.as_ptr()) };
        (!function.is_null())
            .then(|| std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn() -> libc::c_int>(function))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const SHORT: Duration = Duration::from_millis(5);

    #[test]
    fn a_screen_counts_as_locked_only_once_it_is() {
        let looks = Cell::new(0);
        let after_a_while = || looks.replace(looks.get() + 1) >= 3;
        assert!(lock_with(|| Ok(()), after_a_while, Duration::from_secs(5)));
        assert!(!lock_with(|| Ok(()), || false, SHORT), "macOS said yes and did nothing");
        assert!(!lock_with(|| Err("refused".into()), || false, SHORT));
    }

    #[test]
    fn a_locked_screen_is_not_locked_again() {
        assert!(lock_with(|| panic!("asked"), || true, SHORT));
    }

    /// Only looks for it; calling it would lock the screen of whoever runs this.
    #[test]
    #[ignore = "depends on the macOS it runs on"]
    fn hw_this_macos_has_the_function_that_locks() {
        assert!(lock_function().is_some());
    }
}
