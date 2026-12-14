//! Keeping this Mac, but not its display, from going to sleep when idle.

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_foundation::{ns_string, NSActivityOptions, NSProcessInfo};

/// For as long as it lives the Mac does not idle-sleep, and macOS does not slow
/// this app down for having no window in sight. macOS lets go of it as well
/// when the process ends.
pub struct Awake(Retained<ProtocolObject<dyn NSObjectProtocol>>);

// SAFETY: NSProcessInfo may be used from any thread, and the token is only ever
// handed back to it.
unsafe impl Send for Awake {}

impl Awake {
    pub fn hold() -> Awake {
        let reason = ns_string!("MacControl is paused and keeps its connection");
        let options = NSActivityOptions::UserInitiated;
        Awake(NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, reason))
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: what `beginActivityWithOptions` returned, ended once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "asks the power management of a real Mac"]
    fn hw_idle_sleep_is_prevented_only_while_held_and_display_sleep_never() {
        let held = || {
            let listed = std::process::Command::new("pmset").args(["-g", "assertions"]).output().unwrap();
            let ours = format!("pid {}(", std::process::id());
            let text = String::from_utf8_lossy(&listed.stdout).into_owned();
            text.lines().filter(|line| line.contains(&ours)).map(str::to_string).collect::<Vec<_>>()
        };
        assert!(held().is_empty());
        let awake = Awake::hold();
        let lines = held();
        assert!(lines.iter().any(|line| line.contains("PreventUserIdleSystemSleep")), "{lines:?}");
        assert!(!lines.iter().any(|line| line.contains("DisplaySleep")), "{lines:?}");
        drop(awake);
        assert!(held().is_empty());
    }
}
