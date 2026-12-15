//! The host itself, as the LaunchAgent runs it: waits for a viewer's
//! signalling and serves one viewer at a time.

use crate::args::Args;
use crate::shutdown::{self, Current};
use crate::status_file::{self, HostStatus};
use crate::{agent, capture, display, input, lock, log, other_host, power, session, window};
use macremote_transport::local;
use objc2::MainThreadMarker;

/// `options` is the command line the host was started with, for the status file.
pub fn run(args: Args, options: &[String]) -> ! {
    let current = Current::default();
    shutdown::close_on_stop(current.clone());
    // Asking is what makes the app appear in System Settings; the answer may
    // change while we run, so a missing grant is reported, not fatal.
    let screen = capture::access_granted(!args.check);
    let events = input::access_granted(!args.check);
    log::info(&format!(
        "macremote-host {}: screen recording {}, accessibility {}, screen {}, display {:?}",
        env!("CARGO_PKG_VERSION"),
        if screen { "granted" } else { "NOT granted" },
        if events { "granted" } else { "NOT granted" },
        if lock::is_locked() { "locked" } else { "unlocked" },
        display::size(),
    ));
    if args.check {
        std::process::exit(if screen && events { 0 } else { 1 });
    }

    // The agent's host is the one `on` and the log are about, so it takes the
    // place of any other. Any other finds the socket taken and ends.
    if let Some(pid) = local::holder(&args.socket).filter(|_| agent::is_this_process()) {
        log::info(&format!("taking the place of the host that was started by hand as pid {pid}"));
        if let Err(problem) = other_host::stop(&args.socket) {
            log::warn(&problem);
        }
    }
    let listener = local::Listener::bind(&args.socket).unwrap_or_else(|e| {
        log::warn(&format!("cannot listen on {}: {e}", args.socket.display()));
        std::process::exit(1);
    });
    // `main` calls this, so there is one; input for windows asks AppKit things.
    if let Some(main_thread) = MainThreadMarker::new() {
        window::connect(main_thread);
    }
    let mut status = HostStatus {
        pid: std::process::id(),
        options: options.join(" "),
        screen_recording: screen,
        accessibility: events,
        viewer: None,
    };
    status_file::write(&status);
    log::info(&format!("waiting for a viewer's signalling on {} ({:?})", args.socket.display(), args.transport.tuning));
    loop {
        let channel = match listener.accept() {
            Ok(channel) => channel,
            Err(error) => {
                log::warn(&format!("accept failed: {error}"));
                std::thread::sleep(std::time::Duration::from_secs(1));
                continue;
            }
        };
        log::info("a viewer is signalling; opening the direct path");
        // Opening it takes seconds, enough for a sleeping display to wake and
        // become the main one again before the session looks at it.
        power::declare_user_activity();
        match macremote_transport::answer(channel, &args.transport, &|line| log::info(line)) {
            Ok(connection) => {
                let peer = connection.handle.peer();
                log::info(&format!("viewer connected from {peer}"));
                status.viewer = Some(format!("{peer} since {}", log::clock()));
                status_file::write(&status);
                let handle = connection.handle.clone();
                current.set(Some(handle.clone()));
                // Here, on the main thread, and per session: the layout may have changed.
                input::load_keyboard_layout();
                if let Err(error) = session::run(connection, args.session) {
                    log::warn(&format!("session failed: {error}"));
                    handle.close(); // or the viewer waits for a timeout
                }
                current.set(None);
                status.viewer = None;
                status_file::write(&status);
            }
            Err(error) => log::warn(&format!("no connection: {error}")),
        }
    }
}
