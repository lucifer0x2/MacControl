//! `macremote-host on`, `off` and `status`: turning remote control of this Mac
//! on and off, from its own terminal or over ssh.

use crate::status_file::{self, HostStatus};
use crate::{agent, args, other_host};
use macremote_transport::local;
use std::time::{Duration, Instant};

/// How long `on` waits for the new host to report its permissions.
const REPORT_WAIT: Duration = Duration::from_secs(3);

pub fn on(options: &[String]) -> Result<(), String> {
    args::parse(options)?;
    let program = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(|error| format!("cannot tell where this program is: {error}"))?;
    if !agent::in_app_bundle(&program) {
        return Err(format!(
            "{} is not inside MacRemoteHost.app; run the copy in the app, so that the \
             Screen Recording and Accessibility permissions belong to it",
            program.display()
        ));
    }
    status_file::remove(); // what is read below must come from the new host
    let pid = agent::start(&program, options).map_err(|error| format!("could not start the host: {error}"))?;
    println!("Remote control is on: the host runs as pid {pid}{}.", with_options(&options.join(" ")));
    println!("It starts again at every login until `macremote-host off`.");
    match wait_for_report(pid) {
        Some(status) => print_details(&status),
        None => println!("It has not reported yet: see `macremote-host status` or {}", agent::log_path().display()),
    }
    Ok(())
}

pub fn off() -> Result<(), String> {
    let hosts = Hosts::find();
    if !hosts.installed && hosts.reachable().is_none() {
        println!("Remote control is already off.");
        return Ok(());
    }
    let viewer = hosts.report().and_then(|status| status.viewer);
    agent::stop().map_err(|error| format!("could not stop the host: {error}"))?;
    other_host::stop(&local::default_socket_path())
        .map_err(|problem| format!("remote control is not off: {problem}"))?;
    status_file::remove();
    match viewer {
        Some(viewer) => println!("Remote control is off. The viewer connected from {viewer} was disconnected."),
        None => println!("Remote control is off, also after the next login."),
    }
    Ok(())
}

pub fn status() -> Result<(), String> {
    let hosts = Hosts::find();
    let report = hosts.report();
    println!("Remote control: {}", hosts.describe(report.as_ref().map_or("", |status| status.options.as_str())));
    if let Some(status) = report {
        print_details(&status);
    }
    Ok(())
}

/// What there is on this Mac that lets viewers in, or should.
struct Hosts {
    /// The agent is installed: remote control was turned on.
    installed: bool,
    agent: Option<u32>,
    /// A host other than the agent's that has the socket viewers come to.
    by_hand: Option<u32>,
}

impl Hosts {
    fn find() -> Hosts {
        let agent = agent::running_pid();
        let by_hand = local::holder(&local::default_socket_path()).filter(|pid| Some(*pid) != agent);
        Hosts { installed: agent::installed(), agent, by_hand }
    }

    /// The one viewers reach.
    fn reachable(&self) -> Option<u32> {
        self.by_hand.or(self.agent)
    }

    /// What that one last said about itself.
    fn report(&self) -> Option<HostStatus> {
        status_file::read().filter(|status| Some(status.pid) == self.reachable())
    }

    /// The viewer's form reads this too: "off" alone means that nobody gets in.
    fn describe(&self, options: &str) -> String {
        match (self.installed, self.agent, self.by_hand) {
            (false, None, None) => "off".into(),
            (false, Some(pid), None) | (false, _, Some(pid)) => {
                format!("off, but a host still runs as pid {pid}; `macremote-host off` stops it")
            }
            (true, _, Some(pid)) => {
                format!("on, but viewers reach a host started by hand, pid {pid}; `macremote-host on` replaces it")
            }
            (true, Some(pid), None) => format!("on (pid {pid}{})", with_options(options)),
            (true, None, None) => {
                format!("on, but the host is not running; see {}", agent::log_path().display())
            }
        }
    }
}

fn with_options(options: &str) -> String {
    if options.is_empty() {
        String::new()
    } else {
        format!(", options {options}")
    }
}

fn print_details(status: &HostStatus) {
    let granted = |yes: bool| if yes { "granted" } else { "MISSING" };
    println!("Screen Recording: {}", granted(status.screen_recording));
    println!("Accessibility: {}", granted(status.accessibility));
    if !(status.screen_recording && status.accessibility) {
        println!(
            "Allow MacRemote Host under System Settings > Privacy & Security on this Mac, \
             then run `macremote-host on` again."
        );
    }
    println!("Viewer: {}", status.viewer.as_deref().unwrap_or("none connected"));
}

fn wait_for_report(pid: u32) -> Option<HostStatus> {
    let started = Instant::now();
    while started.elapsed() < REPORT_WAIT {
        if let Some(status) = status_file::read().filter(|status| status.pid == pid) {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosts(installed: bool, agent: Option<u32>, by_hand: Option<u32>) -> Hosts {
        Hosts { installed, agent, by_hand }
    }

    #[test]
    fn off_is_said_only_when_nobody_gets_in() {
        assert_eq!(hosts(false, None, None).describe(""), "off");
        for hosts in [hosts(false, Some(7), None), hosts(false, None, Some(7)), hosts(false, Some(3), Some(7))] {
            assert!(hosts.describe("").starts_with("off, but a host still runs as pid 7;"));
            assert_eq!(hosts.reachable(), Some(7));
        }
    }

    #[test]
    fn the_host_that_viewers_reach_is_named() {
        assert_eq!(hosts(true, Some(3), None).describe("--verbose"), "on (pid 3, options --verbose)");
        assert!(hosts(true, None, None).describe("").starts_with("on, but the host is not running"));
        let other = hosts(true, Some(3), Some(7));
        assert!(other.describe("").starts_with("on, but viewers reach a host started by hand, pid 7;"));
        assert_eq!(other.reachable(), Some(7));
    }
}
