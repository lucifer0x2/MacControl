//! The host as a LaunchAgent in the user's GUI session: installed and started
//! by `macremote-host on`, stopped and removed by `macremote-host off`.
//!
//! An installed agent is what "remote control is on" means: launchd starts it
//! at every login and again whenever it exits. Without it nothing listens, so
//! no viewer can connect.

mod plist;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const LABEL: &str = "dev.macremote.host";
const LAUNCHCTL: &str = "/bin/launchctl";
/// launchd needs a moment to let an old instance go before a new one starts.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const START_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(250);

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn plist_path() -> PathBuf {
    home().join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
}

pub fn log_path() -> PathBuf {
    home().join("Library/Logs/MacRemoteHost.log")
}

/// Whether remote control is on: the agent is installed.
pub fn installed() -> bool {
    plist_path().exists()
}

/// The running agent's process, if launchd has one.
pub fn running_pid() -> Option<u32> {
    let output = launchctl(&["print", &service()]).ok()?;
    pid_in(&String::from_utf8_lossy(&output.stdout))
}

/// Whether this process is the agent that launchd runs.
pub fn is_this_process() -> bool {
    std::env::var("XPC_SERVICE_NAME").is_ok_and(|name| name == LABEL)
}

/// Whether `program` sits inside an app bundle, where the Screen Recording and
/// Accessibility grants attach to the bundle's signature.
pub fn in_app_bundle(program: &Path) -> bool {
    let names: Vec<_> = program.ancestors().skip(1).take(3).map(|dir| dir.file_name().unwrap_or_default()).collect();
    names.len() == 3 && names[0] == "MacOS" && names[1] == "Contents" && names[2].to_string_lossy().ends_with(".app")
}

/// Installs the agent to run `program` with `args`, replacing one that runs,
/// and waits until it does. Returns its process id.
pub fn start(program: &Path, args: &[String]) -> io::Result<u32> {
    let plist = plist_path();
    for dir in [plist.parent(), log_path().parent()].into_iter().flatten() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&plist, plist::render(LABEL, program, args, &log_path()))?;
    stop_service()?;
    let target = format!("gui/{}", uid());
    let plist = plist.to_string_lossy();
    let mut last_error = String::new();
    for _ in 0..5 {
        match launchctl(&["bootstrap", &target, &plist]) {
            Ok(output) if output.status.success() => break,
            Ok(output) => last_error = String::from_utf8_lossy(&output.stderr).trim().to_string(),
            Err(error) => last_error = error.to_string(),
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    wait_for(START_TIMEOUT, running_pid).ok_or_else(|| {
        io::Error::other(format!("launchd did not start it ({last_error}); see {}", log_path().display()))
    })
}

/// Stops the agent, which ends any session, and removes it so that it stays
/// off at the next login.
pub fn stop() -> io::Result<()> {
    stop_service()?;
    match fs::remove_file(plist_path()) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn stop_service() -> io::Result<()> {
    if launchctl(&["print", &service()])?.status.success() {
        launchctl(&["bootout", &service()])?;
    }
    let gone = || (!launchctl(&["print", &service()]).is_ok_and(|output| output.status.success())).then_some(());
    wait_for(STOP_TIMEOUT, gone).ok_or_else(|| io::Error::other("launchd did not let the old host go"))
}

fn wait_for<T>(timeout: Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let started = Instant::now();
    loop {
        if let Some(found) = probe() {
            return Some(found);
        }
        if started.elapsed() >= timeout {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

fn service() -> String {
    format!("gui/{}/{LABEL}", uid())
}

fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

fn launchctl(args: &[&str]) -> io::Result<std::process::Output> {
    Command::new(LAUNCHCTL).args(args).output()
}

/// The `pid = N` line of `launchctl print`.
fn pid_in(print: &str) -> Option<u32> {
    print.lines().find_map(|line| line.trim().strip_prefix("pid = ")?.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pid_is_read_from_launchctl_print() {
        let print = "gui/501/dev.macremote.host = {\n\tactive count = 1\n\tpid = 40518\n\tstate = running\n}";
        assert_eq!(pid_in(print), Some(40518));
        assert_eq!(pid_in("gui/501/dev.macremote.host = {\n\tstate = not running\n}"), None);
    }

    #[test]
    fn only_a_program_inside_an_app_bundle_counts() {
        assert!(in_app_bundle(Path::new("/Users/me/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host")));
        assert!(!in_app_bundle(Path::new("/Users/me/src/target/release/macremote-host")));
        assert!(!in_app_bundle(Path::new("/MacOS/macremote-host")));
    }
}
