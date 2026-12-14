//! Lock state of the console session and keeping the display awake.

use crate::{cf, log};
use objc2_core_foundation::CFString;
use objc2_core_graphics::CGSessionCopyCurrentDictionary;
use objc2_io_kit::{
    kIOPMAssertionLevelOn, IOPMAssertionCreateWithName, IOPMAssertionDeclareUserActivity, IOPMAssertionID,
    IOPMAssertionRelease, IOPMUserActiveType,
};

const NAME: &str = "MacRemote viewer connected";

/// Whether the screen of this login session is locked. `false` when the process
/// has no window-server session (for example when started over ssh).
pub fn is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return false };
    let key = CFString::from_static_str("CGSSessionScreenIsLocked");
    // SAFETY: the window server stores this key as a boolean.
    unsafe { cf::get_bool(&session, &*key) }.unwrap_or(false)
}

/// Tells the system the user is active, which wakes a sleeping display.
pub fn declare_user_activity() {
    let mut id: IOPMAssertionID = 0;
    let name = CFString::from_static_str(NAME);
    // SAFETY: `id` outlives the call; the assertion times out by itself.
    let status = unsafe { IOPMAssertionDeclareUserActivity(Some(&name), IOPMUserActiveType::Local, &mut id) };
    if status != 0 {
        log::warn(&format!("IOPMAssertionDeclareUserActivity failed: {status:#x}"));
    }
}

/// Keeps the display from idle-sleeping for as long as it lives.
pub struct DisplayAwake(IOPMAssertionID);

impl DisplayAwake {
    pub fn hold() -> Option<DisplayAwake> {
        let mut id: IOPMAssertionID = 0;
        let kind = CFString::from_static_str("PreventUserIdleDisplaySleep");
        let name = CFString::from_static_str(NAME);
        // SAFETY: `id` outlives the call.
        let status = unsafe { IOPMAssertionCreateWithName(Some(&kind), kIOPMAssertionLevelOn, Some(&name), &mut id) };
        (status == 0).then_some(DisplayAwake(id))
    }
}

impl Drop for DisplayAwake {
    fn drop(&mut self) {
        IOPMAssertionRelease(self.0);
    }
}
