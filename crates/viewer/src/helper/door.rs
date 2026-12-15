//! How the viewer and the program of a window find each other: a socket in a
//! directory that only this user can enter, and a token that only the program
//! the viewer has just started knows. One connection is let in, and with that
//! the door is gone.

use std::ffi::{CString, OsString};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SOCKET: &str = "MACREMOTE_WINDOW_SOCKET";
const TOKEN: &str = "MACREMOTE_WINDOW_TOKEN";
const TOKEN_BYTES: usize = 32;
/// As text, two digits a byte.
const TOKEN_LEN: usize = 2 * TOKEN_BYTES;
/// The longest path of a socket on macOS, without its null byte.
const LONGEST_PATH: usize = 103;
/// Whoever connects has the token at hand.
const TOKEN_WITHIN: Duration = Duration::from_secs(2);

pub(super) struct Door {
    directory: PathBuf,
    listener: UnixListener,
    token: String,
}

impl Door {
    pub fn new() -> io::Result<Door> {
        // The usual directory is the user's own. Somebody may have set a longer
        // one than a socket's path can have.
        Door::below(&[std::env::temp_dir(), PathBuf::from("/tmp")])
    }

    fn below(parents: &[PathBuf]) -> io::Result<Door> {
        let directory = parents.iter().find_map(|parent| private_directory(parent));
        let directory = directory.ok_or_else(|| io::Error::other("no directory for the window's socket"))?;
        let bound = UnixListener::bind(directory.join("s"));
        let listener = bound.inspect_err(|_| drop(std::fs::remove_dir(&directory)))?;
        let mut door = Door { directory, listener, token: String::new() };
        door.token = new_token()?;
        Ok(door)
    }

    /// What the program has to find in its environment to come in.
    pub fn environment(&self) -> Vec<(String, String)> {
        let socket = self.directory.join("s").to_string_lossy().into_owned();
        vec![(SOCKET.into(), socket), (TOKEN.into(), self.token.clone())]
    }

    /// Waits for the program. Others are turned away. `Interrupted` as soon as
    /// the other end of `called_off` is closed.
    pub fn wait(self, within: Duration, called_off: &UnixStream) -> io::Result<UnixStream> {
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match readable([self.listener.as_raw_fd(), called_off.as_raw_fd()], left)? {
                [_, true] => return Err(io::ErrorKind::Interrupted.into()),
                [true, _] => {
                    let (stream, _) = self.listener.accept()?;
                    if self.lets_in(&stream).unwrap_or(false) {
                        widen(&stream);
                        return Ok(stream);
                    }
                }
                _ => return Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    fn lets_in(&self, mut stream: &UnixStream) -> io::Result<bool> {
        if !same_user(stream)? {
            return Ok(false);
        }
        stream.set_read_timeout(Some(TOKEN_WITHIN))?;
        let mut token = [0; TOKEN_LEN];
        stream.read_exact(&mut token)?;
        stream.set_read_timeout(None)?;
        Ok(equal(&token, self.token.as_bytes()))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.directory.join("s"));
        let _ = std::fs::remove_dir(&self.directory);
    }
}

/// What the viewer has put into this program's environment, if it was the viewer
/// that started it.
pub(crate) struct Invitation {
    socket: PathBuf,
    token: OsString,
}

impl Invitation {
    /// Takes it out of the environment as well, so that nobody finds the token
    /// there. Only while the program has a single thread.
    pub fn take() -> Option<Invitation> {
        let (socket, token) = (take_variable(SOCKET), take_variable(TOKEN));
        Some(Invitation { socket: socket?.into(), token: token? })
    }

    pub fn accept(self) -> io::Result<UnixStream> {
        let mut stream = UnixStream::connect(&self.socket)?;
        if !same_user(&stream)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        stream.write_all(self.token.as_bytes())?;
        widen(&stream);
        Ok(stream)
    }
}

fn take_variable(name: &str) -> Option<OsString> {
    let name = CString::new(name).expect("no null byte in it");
    // SAFETY: there is a single thread, so nobody else reads or changes the
    // environment. The value is a string that belongs to this process; it is
    // overwritten within its length, because `unsetenv` leaves it in memory,
    // where `ps` finds it.
    unsafe {
        let value = libc::getenv(name.as_ptr());
        if value.is_null() {
            return None;
        }
        let value = std::slice::from_raw_parts_mut(value.cast::<u8>(), libc::strlen(value));
        let copy = OsString::from_vec(value.to_vec());
        value.fill(0);
        libc::unsetenv(name.as_ptr());
        Some(copy)
    }
}

/// A new directory for this user only, if a socket in it has a path that fits.
fn private_directory(parent: &Path) -> Option<PathBuf> {
    let template = parent.join("macremote-XXXXXX");
    if template.join("s").as_os_str().len() > LONGEST_PATH {
        return None;
    }
    let mut template = CString::new(template.as_os_str().as_bytes()).ok()?.into_bytes_with_nul();
    // SAFETY: a string of our own that ends in a null byte; the function changes
    // its last letters. The directory it makes has mode 0700.
    let made = !unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) }.is_null();
    template.pop();
    made.then(|| PathBuf::from(OsString::from_vec(template)))
}

fn new_token() -> io::Result<String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    // SAFETY: the buffer has the length given, which is within the function's limit.
    if unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn same_user(stream: &UnixStream) -> io::Result<bool> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: a valid socket and two places to write to.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the function only returns a number.
    Ok(user == unsafe { libc::geteuid() })
}

/// Makes room for a whole frame as a rule. macOS gives such a socket 8 KB, and
/// every time that is full the two programs have to take turns.
fn widen(stream: &UnixStream) {
    let bytes: libc::c_int = 1024 * 1024;
    for buffer in [libc::SO_SNDBUF, libc::SO_RCVBUF] {
        // SAFETY: a valid socket and a number of the size given. If macOS does
        // not want to, frames only take longer.
        unsafe {
            let size = size_of_val(&bytes) as libc::socklen_t;
            libc::setsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, buffer, (&raw const bytes).cast(), size);
        }
    }
}

/// Takes the same time wherever the two differ.
fn equal(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && std::hint::black_box(a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b))) == 0
}

/// Waits until something can be read from one of these, or they are closed.
pub(super) fn readable<const N: usize>(sockets: [RawFd; N], within: Duration) -> io::Result<[bool; N]> {
    let deadline = Instant::now() + within;
    loop {
        let mut polled = sockets.map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // Rounded up, else the last millisecond is spent asking again and again.
        let left = deadline.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000);
        // SAFETY: as many entries as the array has.
        let count = unsafe { libc::poll(polled.as_mut_ptr(), N as libc::nfds_t, left.min(i32::MAX as u128) as i32) };
        if count >= 0 {
            return Ok(polled.map(|entry| entry.revents != 0));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests;
