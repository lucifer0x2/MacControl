//! For tests: both ends of a connection on this machine, opened the way a real
//! one is, from the first line of signalling to QUIC. Two sockets on
//! 127.0.0.1 stand in for the STUN servers; nothing leaves the machine.
//!
//! Other crates turn it on with the feature `loopback`, among their
//! dev-dependencies.

use crate::stun::{self, TransactionId};
use crate::{answer, offer, Channel, Connection, Options};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// How long a stand-in for a STUN server waits for the next question. Both
/// sides ask within their first seconds.
const STUN_IDLE: Duration = Duration::from_secs(20);

/// Connects a viewer and a host with these options, whose STUN servers are
/// replaced. Returns what `offer` and `answer` gave.
pub fn connect(viewer: &Options, host: &Options) -> (io::Result<Connection>, io::Result<Connection>) {
    let (viewer_end, host_end) = channels().expect("a socket pair");
    let (viewer, host) = (local(viewer), local(host));
    let hosting = std::thread::spawn(move || answer(host_end, &host, &|_| {}));
    let viewing = offer(viewer_end, &viewer, &|_| {});
    (viewing, hosting.join().expect("the host's thread"))
}

/// These options with STUN servers on this machine.
pub fn local(options: &Options) -> Options {
    let mut options = options.clone();
    options.path.stun_servers = (0..2).map(|_| stun_server().expect("a local socket").to_string()).collect();
    options
}

/// The two ends of a signalling channel.
pub fn channels() -> io::Result<(Channel, Channel)> {
    let (viewer, host) = UnixStream::pair()?;
    Ok((Channel::new(viewer.try_clone()?, viewer), Channel::new(host.try_clone()?, host)))
}

/// Tells everyone who asks the address they asked from, until nobody has for a
/// while.
fn stun_server() -> io::Result<SocketAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_read_timeout(Some(STUN_IDLE))?;
    let address = socket.local_addr()?;
    std::thread::Builder::new().name("loopback-stun".into()).spawn(move || {
        let mut buffer = [0u8; 1500];
        while let Ok((len, from)) = socket.recv_from(&mut buffer) {
            let SocketAddr::V4(from) = from else { continue };
            if stun::is_stun(&buffer[..len]) {
                let id: TransactionId = buffer[8..20].try_into().expect("twelve bytes");
                let _ = socket.send_to(&stun::binding_success(id, from), from);
            }
        }
    })?;
    Ok(address)
}
