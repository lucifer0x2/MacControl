//! Whether this Mac lets itself be controlled, and turning that on and off.
//!
//! That is the host's business: it is an app of its own, MacRemoteHost.app,
//! because the Screen Recording and Accessibility permissions belong to it.
//! This module runs its command line (`status`, `on`, `off`). The released
//! viewer carries a copy of the host and installs it when it is first needed.

mod install;

use install::{differs, install};
use std::path::{Path, PathBuf};
use std::process::Command;

const APP: &str = "MacRemoteHost.app";
const PROGRAM: &str = "Contents/MacOS/macremote-host";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// There is no host on this Mac, and none to install.
    NoHost,
    Off,
    /// Switched off, but a host still runs and lets viewers in.
    Leftover,
    /// The host's command line did not say, for this reason.
    Unknown(String),
    /// On, but the host has not said anything about itself.
    Silent,
    On(Report),
}

/// What the running host says about itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub screen_recording: bool,
    pub accessibility: bool,
    pub viewer: Option<String>,
    /// The viewer brought a different host than the one that runs.
    pub outdated: bool,
}

/// Takes a fraction of a second; not for the main thread.
pub fn access() -> Access {
    let (installed, carried) = (installed(), carried());
    if !installed.join(PROGRAM).exists() {
        return if carried.is_some() { Access::Off } else { Access::NoHost };
    }
    match ask(&installed) {
        Access::On(report) => Access::On(Report { outdated: differs(carried.as_deref(), &installed), ..report }),
        access => access,
    }
}

/// Takes seconds: launchd has to start or stop the host.
pub fn allow(on: bool) -> Result<(), String> {
    let installed = installed();
    if on {
        let broken = matches!(ask(&installed), Access::Unknown(_));
        if let Some(carried) = carried().filter(|carried| broken || differs(Some(carried), &installed)) {
            install(&carried, &installed)?;
        }
    }
    run(&installed, if on { "on" } else { "off" }).map(drop)
}

/// Where the viewer on another Mac looks for it too.
fn installed() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    home.join("Applications").join(APP)
}

/// The host inside the viewer's own app bundle.
fn carried() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = program.parent()?.parent()?.join("Helpers").join(APP);
    app.join(PROGRAM).exists().then_some(app)
}

fn ask(app: &Path) -> Access {
    run(app, "status").map_or_else(Access::Unknown, |status| parse(&status))
}

fn run(app: &Path, command: &str) -> Result<String, String> {
    let output = Command::new(app.join(PROGRAM)).arg(command).output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(first_line(&output.stderr))
    }
}

/// The host's complaint comes first, a hint at its help after it.
fn first_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    text.lines().next().unwrap_or("the host gave no reason").trim_start_matches("macremote-host: ").to_string()
}

/// Reads `macremote-host status`.
fn parse(status: &str) -> Access {
    let field = |key: &str| status.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(": "));
    match field("Remote control") {
        Some("off") => return Access::Off,
        Some(state) if state.starts_with("off") => return Access::Leftover,
        Some(state) if state.starts_with("on") => {}
        _ => return Access::Unknown("the host's answer is not understood".into()),
    }
    let Some(screen_recording) = field("Screen Recording") else { return Access::Silent };
    Access::On(Report {
        screen_recording: screen_recording == "granted",
        accessibility: field("Accessibility") == Some("granted"),
        viewer: field("Viewer").filter(|viewer| *viewer != "none connected").map(str::to_string),
        outdated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_hosts_status_is_understood() {
        assert_eq!(parse("Remote control: off\n"), Access::Off);
        let leftover = "Remote control: off, but a host still runs as pid 7; `macremote-host off` stops it\n\
                        Screen Recording: granted\nAccessibility: granted\nViewer: none connected\n";
        assert_eq!(parse(leftover), Access::Leftover);
        assert!(matches!(parse(""), Access::Unknown(_)));
        assert_eq!(parse("Remote control: on (pid 7)\n"), Access::Silent);
        let idle = "Remote control: on (pid 7)\nScreen Recording: granted\nAccessibility: MISSING\n\
                    Allow MacRemote Host under System Settings.\nViewer: none connected\n";
        assert_eq!(parse(idle), Access::On(Report { screen_recording: true, ..Report::default() }));
        let busy = "Remote control: on (pid 7, options --verbose)\nScreen Recording: granted\n\
                    Accessibility: granted\nViewer: 203.0.113.7:61000 since 08:12:03Z\n";
        let Access::On(report) = parse(busy) else { panic!("it is on") };
        assert!(report.screen_recording && report.accessibility);
        assert_eq!(report.viewer.as_deref(), Some("203.0.113.7:61000 since 08:12:03Z"));
    }

    #[test]
    fn a_host_that_cannot_be_asked_is_not_taken_to_be_off() {
        let app = std::env::temp_dir().join(format!("mr-this-mac-{}", std::process::id())).join(APP);
        let program = app.join(PROGRAM);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "#!/bin/sh\necho 'Remote control: off'\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(ask(&app), Access::Unknown(reason) if reason.contains("denied")));
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(ask(&app), Access::Off);
        fs::remove_dir_all(app.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_the_hosts_own_complaint_is_shown() {
        assert_eq!(
            first_line(b"macremote-host: could not start the host: x\n(see macremote-host --help)\n"),
            "could not start the host: x"
        );
        assert_eq!(first_line(b""), "the host gave no reason");
    }
}
