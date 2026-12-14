//! What this process asks of the Mac's power management: waking the display,
//! and keeping the display or the whole Mac from going to sleep when idle.

use crate::log;
use objc2_core_foundation::CFString;
use objc2_io_kit::{
    kIOPMAssertionLevelOn, IOPMAssertionCreateWithName, IOPMAssertionDeclareUserActivity, IOPMAssertionID,
    IOPMAssertionRelease, IOPMUserActiveType,
};

const NAME: &str = "MacControl viewer connected";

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

/// Keeps the display, or only the Mac, from idle sleep for as long as it
/// lives. macOS lets go of it as well when the process ends.
pub struct Awake(Option<IOPMAssertionID>);

impl Awake {
    /// The display stays on, and with it the Mac.
    pub fn display() -> Awake {
        Awake(assertion("PreventUserIdleDisplaySleep"))
    }

    /// The Mac stays awake, but its display may go to sleep.
    pub fn system() -> Awake {
        Awake(assertion("PreventUserIdleSystemSleep"))
    }

    /// Takes the place of what was held, without a moment of neither.
    pub fn change(&mut self, to: Awake) {
        *self = to;
    }
}

fn assertion(kind: &'static str) -> Option<IOPMAssertionID> {
    let mut id: IOPMAssertionID = 0;
    let (kind_name, name) = (CFString::from_static_str(kind), CFString::from_static_str(NAME));
    // SAFETY: `id` outlives the call.
    let status = unsafe { IOPMAssertionCreateWithName(Some(&kind_name), kIOPMAssertionLevelOn, Some(&name), &mut id) };
    if status != 0 {
        log::warn(&format!("{kind} was refused: {status:#x}"));
    }
    (status == 0).then_some(id)
}

impl Drop for Awake {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            IOPMAssertionRelease(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kinds of assertion this process holds, as `pmset` lists them.
    fn held() -> Vec<String> {
        let listed = std::process::Command::new("pmset").args(["-g", "assertions"]).output().unwrap();
        let ours = format!("pid {}(", std::process::id());
        let text = String::from_utf8_lossy(&listed.stdout).into_owned();
        let kinds = ["PreventUserIdleDisplaySleep", "PreventUserIdleSystemSleep"];
        let lines = text.lines().filter(|line| line.contains(&ours));
        lines.filter_map(|line| kinds.iter().find(|kind| line.contains(*kind))).map(|kind| kind.to_string()).collect()
    }

    #[test]
    #[ignore = "asks the power management of a real Mac"]
    fn hw_only_the_wanted_sleep_is_prevented_and_only_while_held() {
        assert!(held().is_empty());
        let mut awake = Awake::display();
        assert_eq!(held(), ["PreventUserIdleDisplaySleep"]);
        awake.change(Awake::system());
        assert_eq!(held(), ["PreventUserIdleSystemSleep"]);
        drop(awake);
        assert!(held().is_empty());
    }
}
