//! A host that launchd does not run: one opened like any app, as macOS itself
//! does with "Quit & Reopen" when a permission is granted, or one started in a
//! terminal. Viewers reach it as they would the LaunchAgent's.

use macremote_transport::local;
use std::path::Path;
use std::time::{Duration, Instant};

/// It tells its viewer first, see `shutdown`.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);

/// Stops whatever host listens on `socket` and waits until it is gone.
pub fn stop(socket: &Path) -> Result<(), String> {
    let started = Instant::now();
    let mut asked = None;
    while let Some(pid) = local::holder(socket) {
        if asked != Some(pid) {
            asked = Some(pid);
            // SAFETY: no memory is involved. The process holds the claim of a
            // host right now, so the number has not passed to another one.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
        }
        if started.elapsed() >= STOP_TIMEOUT {
            return Err(format!("the host that runs as pid {pid} does not stop"));
        }
        std::thread::sleep(POLL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_transport::local::Listener;
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    const SOCKET: &str = "MACREMOTE_TEST_OTHER_HOST";

    /// Not a test of its own: what the other process of the test below runs.
    #[test]
    fn listen_for_another_test() {
        let Some(socket) = std::env::var_os(SOCKET) else { return };
        let _listener = Listener::bind(Path::new(&socket)).unwrap();
        println!("\nlistening");
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn it_is_stopped_and_its_socket_is_free_then() {
        let dir = std::env::temp_dir().join(format!("mr-other-host-{}", std::process::id()));
        let socket = dir.join("signal.sock");
        assert_eq!(stop(&socket), Ok(()), "nothing to stop");
        let mut other = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "other_host::tests::listen_for_another_test", "--nocapture"])
            .env(SOCKET, &socket)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(other.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap() == "listening"));
        assert!(Listener::bind(&socket).is_err(), "it is not taken from it");
        assert_eq!(stop(&socket), Ok(()));
        assert!(!other.wait().unwrap().success(), "ended by the signal");
        assert!(Listener::bind(&socket).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
