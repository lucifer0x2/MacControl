//! The viewer's end of the signalling channel: a command on the host Mac,
//! started over ssh, whose standard input and output are the channel.

use crate::signal::Channel;
use std::io::{self, BufRead, BufReader};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The exit status ssh uses for its own failures: name lookup, refused
/// connection, authentication.
const SSH_FAILED: i32 = 255;
/// How long to wait for ssh to exit once the channel closed.
const EXIT_WAIT: Duration = Duration::from_millis(500);

/// Kills the ssh process when dropped; keep it until the connection is up.
pub struct Session {
    child: Child,
    /// The last line ssh wrote to standard error.
    last_error: Arc<Mutex<Option<String>>>,
}

/// Runs `remote_command` on `destination`. Needs key or agent authentication:
/// ssh must not stop to ask for anything.
pub fn open(destination: &str, remote_command: &str) -> io::Result<(Channel, Session)> {
    let mut child = Command::new("ssh")
        .args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-T", "--", destination, remote_command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take().expect("stdin was piped");
    let stdout = child.stdout.take().expect("stdout was piped");
    let last_error = Arc::new(Mutex::new(None));
    let stderr = child.stderr.take().expect("stderr was piped");
    let keep = last_error.clone();
    std::thread::Builder::new().name("ssh-stderr".into()).spawn(move || pass_on(stderr, &keep))?;
    Ok((Channel::new(stdout, stdin), Session { child, last_error }))
}

/// ssh's messages still go to standard error, and the last one is kept.
fn pass_on(stderr: ChildStderr, last: &Mutex<Option<String>>) {
    for line in BufReader::new(stderr).lines() {
        let Ok(line) = line else { return };
        eprintln!("{line}");
        if !line.trim().is_empty() {
            *last.lock().unwrap() = Some(line.trim().to_string());
        }
    }
}

impl Session {
    /// After the channel failed: what ssh said, if ssh itself failed. The
    /// channel only knows that it closed; ssh knows that the name did not
    /// resolve or the key was refused.
    pub fn failure(&mut self) -> Option<String> {
        let started = Instant::now();
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < EXIT_WAIT => std::thread::sleep(Duration::from_millis(20)),
                _ => return None,
            }
        };
        // The reader thread may still hold ssh's last line.
        std::thread::sleep(Duration::from_millis(20));
        let line = self.last_error.lock().unwrap().clone();
        (status.code() == Some(SSH_FAILED)).then(|| line.unwrap_or_else(|| "ssh failed".to_string()))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
