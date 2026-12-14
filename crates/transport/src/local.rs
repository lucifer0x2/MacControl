//! The host's end of the signalling channel.
//!
//! The host runs in the GUI session, where ssh cannot start it. So it listens
//! on a Unix socket only its user can open, and the command ssh does start
//! (`relay`) copies its standard input and output to that socket. No video
//! passes here: once the direct path is up the relay ends.

mod claim;

pub use claim::holder;

use crate::signal::Channel;
use claim::Claim;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// `~/.macremote/signal.sock`
pub fn default_socket_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".macremote").join("signal.sock")
}

pub struct Listener {
    inner: UnixListener,
    _claim: Claim,
}

impl Listener {
    /// Replaces a socket left by an earlier run, but fails with `AddrInUse`
    /// while another process listens there. The directory is created for the
    /// user alone, which is what keeps other users out.
    pub fn bind(path: &Path) -> io::Result<Listener> {
        if let Some(dir) = path.parent() {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let claim = Claim::take(path)?;
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let inner = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(Listener { inner, _claim: claim })
    }

    /// Blocks until a relay connects.
    pub fn accept(&self) -> io::Result<Channel> {
        let (stream, _) = self.inner.accept()?;
        Ok(Channel::new(stream.try_clone()?, stream))
    }
}

/// Copies standard input to the socket and the socket to standard output
/// until either side ends.
pub fn relay(path: &Path) -> io::Result<()> {
    let stream = UnixStream::connect(path)?;
    let mut upstream = stream.try_clone()?;
    std::thread::Builder::new().name("relay-in".into()).spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut upstream);
        let _ = upstream.shutdown(std::net::Shutdown::Both);
    })?;
    let mut downstream = stream;
    let mut stdout = io::stdout().lock();
    let mut buffer = [0u8; 4096];
    loop {
        // Not `io::copy`: every line must reach ssh at once.
        match io::Read::read(&mut downstream, &mut buffer)? {
            0 => return Ok(()),
            len => {
                stdout.write_all(&buffer[..len])?;
                stdout.flush()?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::Signal;
    use std::time::Duration;

    #[test]
    fn a_relay_connection_becomes_a_channel_and_the_socket_is_private() {
        let dir = std::env::temp_dir().join(format!("mr-test-{}", std::process::id()));
        let path = dir.join("signal.sock");
        let listener = Listener::bind(&path).unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        // What an earlier run left is replaced.
        drop(listener);
        let listener = Listener::bind(&path).unwrap();

        let mut client = UnixStream::connect(&path).unwrap();
        let mut channel = listener.accept().unwrap();
        client.write_all(b"opened sockets=7\n").unwrap();
        assert_eq!(channel.receive(Duration::from_secs(1), "x").unwrap(), Signal::Opened { sockets: 7 });
        channel.send(&Signal::Opened { sockets: 8 }).unwrap();
        let mut reply = [0u8; 17];
        io::Read::read_exact(&mut client, &mut reply).unwrap();
        assert_eq!(&reply, b"opened sockets=8\n");
        fs::remove_dir_all(&dir).unwrap();
    }
}
