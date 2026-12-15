//! The process behind a window: when it started, and which app it is.

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};

/// When a process started. Its number may pass to another process later, but not
/// together with this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Started {
    seconds: u64,
    micros: u64,
}

#[cfg(test)]
impl Started {
    pub fn at(seconds: u64) -> Started {
        Started { seconds, micros: 0 }
    }
}

/// `None` when there is no such process, or it belongs to another user.
pub fn started(pid: i32) -> Option<Started> {
    // SAFETY: a struct of numbers, for which all zeroes is a value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the buffer is as large as the call is told.
    let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
    (got == size).then_some(Started { seconds: info.pbi_start_tvsec, micros: info.pbi_start_tvusec })
}

/// The file name of the program that a process runs.
pub fn program(pid: i32) -> Option<String> {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as large as the call is told.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
    let path = std::str::from_utf8(path.get(..usize::try_from(length).ok()?)?).ok()?;
    path.rsplit('/').next().filter(|name| !name.is_empty()).map(str::to_string)
}

/// An app that runs, as far as it decides whether its windows are offered.
#[derive(Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub bundle_id: Option<String>,
    /// It has a Dock icon, unlike a menu bar item or a part of the system.
    pub regular: bool,
}

/// `None` when the process is no app.
pub fn app(pid: i32) -> Option<App> {
    // What AppKit returns would otherwise stay until the thread ends.
    autoreleasepool(|_| {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        Some(App {
            name: app.localizedName().map(|name| name.to_string()).unwrap_or_default(),
            bundle_id: app.bundleIdentifier().map(|id| id.to_string()),
            regular: app.activationPolicy() == NSApplicationActivationPolicy::Regular,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn a_process_keeps_its_start_and_another_has_its_own() {
        let me = std::process::id() as i32;
        assert!(started(me).is_some());
        assert!(program(me).is_some_and(|name| name.starts_with("macremote_host")));
        assert_eq!(started(me), started(me));
        let mut other = Command::new("/bin/cat").stdin(Stdio::piped()).spawn().unwrap();
        let of_the_other = started(other.id() as i32);
        assert!(of_the_other.is_some() && of_the_other != started(me));
        drop(other.stdin.take()); // ends it
        other.wait().unwrap();
        assert_eq!(started(other.id() as i32), None, "gone");
    }

    /// What this process has in memory, in bytes.
    fn memory() -> u64 {
        // SAFETY: a struct of numbers, for which all zeroes is a value, and a
        // call that fills it in.
        unsafe {
            let mut info: libc::rusage_info_v4 = std::mem::zeroed();
            libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V4, (&raw mut info).cast());
            info.ri_phys_footprint
        }
    }

    /// The session's threads have no pool of their own.
    #[test]
    #[ignore = "needs the Dock, and nothing else in this process"]
    fn hw_asking_about_an_app_leaves_nothing_behind() {
        let dock = objc2_foundation::ns_string!("com.apple.dock");
        let dock = NSRunningApplication::runningApplicationsWithBundleIdentifier(dock).firstObject().unwrap();
        let pid = dock.processIdentifier();
        let grown = std::thread::spawn(move || {
            (0..2000).for_each(|_| assert!(app(pid).is_some()));
            let before = memory();
            (0..20_000).for_each(|_| _ = app(pid));
            memory().saturating_sub(before)
        });
        let grown = grown.join().unwrap();
        println!("20000 questions left {} KB", grown / 1024);
        assert!(grown < 1024 * 1024);
    }

    #[test]
    fn no_process_has_no_start_and_is_no_app() {
        assert_eq!((started(-1), program(-1)), (None, None));
        assert!(app(-1).is_none());
        // This test program: it runs, but is no app.
        assert!(!app(std::process::id() as i32).is_some_and(|app| app.regular));
    }
}
