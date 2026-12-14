//! One host per signalling socket. A socket is taken over by removing its
//! file, which the host that listens on it does not notice: it runs on out of
//! reach, or comes back into it, while everybody looks at the other one. So a
//! host holds a lock next to the socket for as long as it lives.
//!
//! It is a POSIX record lock because the system then tells whose it is, and
//! lets go of it however the process ends. Such a lock is also lost when its
//! own process closes the file a second time, so whoever holds a `Claim` must
//! not call `holder` for the same socket.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// Lasts until it is dropped or the process ends.
pub struct Claim {
    _locked: File,
}

impl Claim {
    /// Fails with `AddrInUse` while another process has it.
    pub fn take(socket: &Path) -> io::Result<Claim> {
        let file =
            OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(beside(socket))?;
        match lock_call(&file, libc::F_SETLK) {
            Ok(_) => Ok(Claim { _locked: file }),
            Err(error) if matches!(error.raw_os_error(), Some(libc::EACCES | libc::EAGAIN)) => {
                let whose = holder(socket).map_or(String::new(), |pid| format!(" as pid {pid}"));
                Err(io::Error::new(io::ErrorKind::AddrInUse, format!("another host runs there{whose}")))
            }
            Err(error) => Err(error),
        }
    }
}

/// The process, other than this one, that has claimed `socket`.
pub fn holder(socket: &Path) -> Option<u32> {
    let file = OpenOptions::new().read(true).write(true).open(beside(socket)).ok()?;
    let found = lock_call(&file, libc::F_GETLK).ok()?;
    (found.l_type != libc::F_UNLCK as libc::c_short).then_some(found.l_pid as u32)
}

fn beside(socket: &Path) -> PathBuf {
    let mut name = socket.as_os_str().to_owned();
    name.push(".lock");
    name.into()
}

/// `command` for a write lock on the whole file.
fn lock_call(file: &File, command: libc::c_int) -> io::Result<libc::flock> {
    let mut lock = libc::flock {
        l_start: 0,
        l_len: 0,
        l_pid: 0,
        l_type: libc::F_WRLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
    };
    // SAFETY: an open file, and a valid lock description that outlives the call.
    match unsafe { libc::fcntl(file.as_raw_fd(), command, &mut lock) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(lock),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    const SOCKET: &str = "MACREMOTE_TEST_CLAIM";

    /// Not a test of its own: what the other process of the test below runs.
    #[test]
    fn hold_a_claim_for_another_test() {
        let Some(socket) = std::env::var_os(SOCKET) else { return };
        let _claim = Claim::take(Path::new(&socket)).unwrap();
        println!("\nclaimed");
        let _ = io::stdin().read_line(&mut String::new());
    }

    /// The tests run in one process, and a process does not shut itself out.
    fn another_process(socket: &Path) -> Child {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "local::claim::tests::hold_a_claim_for_another_test", "--nocapture"])
            .env(SOCKET, socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap() == "claimed"));
        child
    }

    #[test]
    fn a_socket_is_claimed_by_one_process_until_it_ends() {
        let dir = std::env::temp_dir().join(format!("mr-claim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("signal.sock");
        assert_eq!(holder(&socket), None, "there is no file yet");
        let mut other = another_process(&socket);
        assert_eq!(holder(&socket), Some(other.id()));
        let error = Claim::take(&socket).err().expect("it is taken");
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        assert!(error.to_string().ends_with(&format!("pid {}", other.id())), "{error}");
        // Even when it has no chance to tidy up.
        other.kill().unwrap();
        other.wait().unwrap();
        assert_eq!(holder(&socket), None);
        assert!(Claim::take(&socket).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
