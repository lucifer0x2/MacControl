//! Whether this Mac lets itself be controlled, and turning that on and off.
//!
//! That is the host's business: it is an app of its own, MacRemoteHost.app,
//! because the Screen Recording and Accessibility permissions belong to it.
//! This module runs its command line (`status`, `on`, `off`). The released
//! viewer carries a copy of the host and installs it when it is first needed.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const APP: &str = "MacRemoteHost.app";
const PROGRAM: &str = "Contents/MacOS/macremote-host";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Access {
    /// There is no host on this Mac, and none to install.
    NoHost,
    Off,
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
    match run(&installed, "status").map(|text| parse(&text)) {
        Ok(Access::On(report)) => Access::On(Report { outdated: differs(carried.as_deref(), &installed), ..report }),
        Ok(access) => access,
        Err(_) => Access::Off,
    }
}

/// Takes seconds: launchd has to start or stop the host.
pub fn allow(on: bool) -> Result<(), String> {
    let installed = installed();
    if on {
        let carried = carried();
        if differs(carried.as_deref(), &installed) {
            install(&carried.expect("it differs, so it is there"), &installed)?;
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

/// Whether there is a carried host and it is not the installed one.
fn differs(carried: Option<&Path>, installed: &Path) -> bool {
    let program = |app: &Path| fs::read(app.join(PROGRAM)).ok();
    carried.is_some_and(|carried| program(carried) != program(installed))
}

/// The old app makes way only once the new one is complete.
fn install(carried: &Path, installed: &Path) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("cannot install {}: {error}", installed.display());
    let fresh = installed.with_extension("new");
    let _ = fs::remove_dir_all(&fresh);
    // ditto keeps the signature and the permission bits.
    let copied = Command::new("/usr/bin/ditto").arg(carried).arg(&fresh).output().map_err(failed)?;
    if !copied.status.success() {
        return Err(format!("cannot install the host: {}", last_line(&copied.stderr)));
    }
    if installed.exists() {
        fs::remove_dir_all(installed).map_err(failed)?;
    }
    fs::rename(&fresh, installed).map_err(failed)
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

fn last_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr).lines().last().unwrap_or("no reason given").to_string()
}

/// Reads `macremote-host status`.
fn parse(status: &str) -> Access {
    let field = |key: &str| status.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(": "));
    if !field("Remote control").is_some_and(|state| state.starts_with("on")) {
        return Access::Off;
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

    #[test]
    fn the_hosts_status_is_understood() {
        assert_eq!(parse("Remote control: off\n"), Access::Off);
        assert_eq!(parse("Remote control: off, but a host still runs as pid 7\n"), Access::Off);
        assert_eq!(parse(""), Access::Off);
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
    fn a_carried_host_replaces_an_older_one_and_then_no_longer_differs() {
        let dir = std::env::temp_dir().join(format!("mr-this-mac-{}", std::process::id()));
        let host = |name: &str, content: &str| {
            let app = dir.join(name).join(APP);
            fs::create_dir_all(app.join(PROGRAM).parent().unwrap()).unwrap();
            fs::write(app.join(PROGRAM), content).unwrap();
            app
        };
        let (carried, installed) = (host("carried", "new"), host("installed", "old"));
        assert!(!differs(None, &installed), "nothing to install");
        assert!(differs(Some(&carried), &installed));
        install(&carried, &installed).unwrap();
        assert!(!differs(Some(&carried), &installed));
        // And where there was none.
        fs::remove_dir_all(&installed).unwrap();
        assert!(differs(Some(&carried), &installed));
        install(&carried, &installed).unwrap();
        assert_eq!(fs::read(installed.join(PROGRAM)).unwrap(), b"new");
        assert!(!installed.with_extension("new").exists());
        fs::remove_dir_all(&dir).unwrap();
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
