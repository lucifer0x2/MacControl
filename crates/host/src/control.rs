//! `macremote-host on`, `off` and `status`: turning remote control of this Mac
//! on and off, from its own terminal or over ssh.

use crate::status_file::{self, HostStatus};
use crate::{agent, args};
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
    let running = agent::running_pid();
    if !agent::installed() && running.is_none() {
        println!("Remote control is already off.");
        return Ok(());
    }
    let viewer = status_file::read().filter(|status| Some(status.pid) == running).and_then(|status| status.viewer);
    agent::stop().map_err(|error| format!("could not stop the host: {error}"))?;
    status_file::remove();
    match viewer {
        Some(viewer) => println!("Remote control is off. The viewer connected from {viewer} was disconnected."),
        None => println!("Remote control is off, also after the next login."),
    }
    Ok(())
}

pub fn status() -> Result<(), String> {
    let pid = agent::running_pid();
    let report = status_file::read().filter(|status| Some(status.pid) == pid);
    match (agent::installed(), pid) {
        (false, None) => println!("Remote control: off"),
        (false, Some(pid)) => println!("Remote control: off, but a host still runs as pid {pid}"),
        (true, None) => {
            println!("Remote control: on, but the host is not running; see {}", agent::log_path().display())
        }
        (true, Some(pid)) => {
            let options = report.as_ref().map_or("", |status| status.options.as_str());
            println!("Remote control: on (pid {pid}{})", with_options(options));
        }
    }
    if let Some(status) = report {
        print_details(&status);
    }
    Ok(())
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
