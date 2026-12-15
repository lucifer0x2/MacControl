//! QUIC on the punched socket: the encrypted, paced, loss-recovering part.
//!
//! The host is the QUIC server and the viewer the client, whichever of them
//! held the many sockets during the punch. The connection carries one
//! two-way stream, whose first bytes are the viewer's token, datagrams,
//! one-way streams from the host to the viewer (see `frames`), and short-lived
//! two-way streams for large data (see `bulk`).

use crate::bulk;
use crate::congestion::{self, Algorithm};
use crate::conn::Connection;
use crate::pacer::PacedSocket;
use crate::secure::{self, Fingerprint, Identity, Token};
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{Endpoint, EndpointConfig, IdleTimeout, TokioRuntime, TransportConfig, VarInt};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::time::timeout;

/// The NAT mapping of this path dies between 90 s and 150 s of silence.
const KEEP_ALIVE: Duration = Duration::from_secs(2);
/// Shorter than the viewer waits for an answer to its signalling, so that a
/// viewer that reconnects after a crash finds the host free again.
const IDLE_TIMEOUT: Duration = Duration::from_secs(8);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const RECEIVE_BUFFER_BYTES: libc::c_int = 4 * 1024 * 1024;
/// Datagrams handed over and not yet given to the pacer. Small, for the same
/// reason as the send window: sending blocks once the path is behind.
const DATAGRAM_SEND_BUFFER_BYTES: usize = 64 * 1024;
/// Datagrams that arrived and were not read yet; the oldest are dropped
/// beyond this.
const DATAGRAM_RECEIVE_BUFFER_BYTES: usize = 8 * 1024 * 1024;
/// One-way streams the host may have open towards the viewer. The viewer
/// frees one when it has read or stopped it, and tells the host of the room
/// once an eighth of this has been freed. At 60 frames a second, one stream
/// each, this is several seconds of video that the viewer has not taken in.
const VIEWER_INCOMING_STREAMS: u32 = 512;
pub(crate) const CLOSE_REFUSED: u32 = 1;

#[derive(Debug, Clone, Copy)]
pub struct Tuning {
    pub algorithm: Algorithm,
    /// The fastest packets are spaced; see `pacer` and `congestion`. The
    /// path passed 70 packets in 8 ms (84 Mbps) and dropped most of 420.
    pub max_pacing_bps: u64,
    /// How many bytes may be handed to QUIC and not yet acknowledged before
    /// a write blocks. Small on the sending side of video, so that a slow
    /// path shows up in the sender's own queue instead of hiding here.
    pub send_window_bytes: u64,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning { algorithm: Algorithm::Ceiling, max_pacing_bps: 60_000_000, send_window_bytes: 256 * 1024 }
    }
}

/// `incoming_streams`: how many one-way streams the other side may have open.
/// Each may hold `stream_receive_window` (quinn's default, 1.25 MB) unread,
/// which no frame so far comes near; the connection as a whole is not limited.
fn transport(tuning: Tuning, pacing_bps: &Arc<AtomicU64>, incoming_streams: u32) -> Arc<TransportConfig> {
    let mut config = TransportConfig::default();
    config
        .keep_alive_interval(Some(KEEP_ALIVE))
        .max_idle_timeout(Some(IdleTimeout::try_from(IDLE_TIMEOUT).expect("a small timeout")))
        .send_window(tuning.send_window_bytes)
        .datagram_send_buffer_size(DATAGRAM_SEND_BUFFER_BYTES)
        .datagram_receive_buffer_size(Some(DATAGRAM_RECEIVE_BUFFER_BYTES))
        .max_concurrent_bidi_streams(VarInt::from_u32(1 + bulk::STREAMS))
        .max_concurrent_uni_streams(VarInt::from_u32(incoming_streams))
        .congestion_controller_factory(congestion::factory(
            tuning.algorithm,
            pacing_bps.clone(),
            tuning.max_pacing_bps,
        ));
    Arc::new(config)
}

/// Threads that run the QUIC state machine. Their timers are ordinary ones;
/// what needs precise timing happens on the pacer's thread.
pub(crate) fn runtime() -> io::Result<Arc<Runtime>> {
    let runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("transport").enable_all().build()?;
    Ok(Arc::new(runtime))
}

fn endpoint(
    runtime: &Runtime,
    socket: UdpSocket,
    server: Option<quinn::ServerConfig>,
    pacing_bps: Arc<AtomicU64>,
) -> io::Result<Endpoint> {
    socket.set_read_timeout(None)?;
    socket.set_nonblocking(true)?;
    grow_receive_buffer(&socket);
    let _context = runtime.enter();
    let paced = PacedSocket::new(socket, pacing_bps)?;
    Endpoint::new_with_abstract_socket(EndpointConfig::default(), server, paced, Arc::new(TokioRuntime))
}

/// Host side: waits on `socket` for the viewer that holds `token`.
/// `listening` runs once the endpoint accepts packets.
pub fn serve(
    socket: UdpSocket,
    identity: Identity,
    token: Token,
    tuning: Tuning,
    listening: impl FnOnce() -> io::Result<()>,
) -> io::Result<Connection> {
    let runtime = runtime()?;
    let crypto = QuicServerConfig::try_from(identity.server_config()?).map_err(io::Error::other)?;
    let pacing_bps = Arc::new(AtomicU64::new(tuning.max_pacing_bps));
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    config.transport_config(transport(tuning, &pacing_bps, 0));
    let endpoint = endpoint(&runtime, socket, Some(config), pacing_bps.clone())?;
    listening()?;
    let (connection, send, recv) = runtime.block_on(async {
        let accepting = async {
            loop {
                let incoming = endpoint.accept().await.ok_or_else(|| io::Error::other("the endpoint closed"))?;
                // A failed attempt (a stray packet, a wrong peer) must not end
                // the wait for the right one.
                let Ok(connection) = incoming.await else { continue };
                let Ok((send, mut recv)) = connection.accept_bi().await else { continue };
                let mut presented = [0u8; crate::signal::TOKEN_LEN];
                if recv.read_exact(&mut presented).await.is_ok() && secure::same_secret(&presented, &token) {
                    return Ok::<_, io::Error>((connection, send, recv));
                }
                connection.close(VarInt::from_u32(CLOSE_REFUSED), b"wrong token");
            }
        };
        timeout(HANDSHAKE_TIMEOUT, accepting).await.map_err(|_| timed_out("the viewer did not connect"))?
    })?;
    Ok(Connection::new(runtime, endpoint, connection, send, recv, pacing_bps))
}

/// Viewer side: connects from `socket` to the host at `peer`, accepting only
/// the certificate with this fingerprint.
pub fn dial(
    socket: UdpSocket,
    peer: SocketAddr,
    fingerprint: Fingerprint,
    token: Token,
    tuning: Tuning,
) -> io::Result<Connection> {
    let runtime = runtime()?;
    let crypto = QuicClientConfig::try_from(secure::client_config(fingerprint)?).map_err(io::Error::other)?;
    let pacing_bps = Arc::new(AtomicU64::new(tuning.max_pacing_bps));
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    config.transport_config(transport(tuning, &pacing_bps, VIEWER_INCOMING_STREAMS));
    let endpoint = endpoint(&runtime, socket, None, pacing_bps.clone())?;
    let (connection, send, recv) = runtime.block_on(async {
        let connecting = async {
            let connecting = endpoint.connect_with(config, peer, secure::SERVER_NAME).map_err(io::Error::other)?;
            let connection = connecting.await?;
            let (mut send, recv) = connection.open_bi().await?;
            send.write_all(&token).await?;
            Ok::<_, io::Error>((connection, send, recv))
        };
        timeout(HANDSHAKE_TIMEOUT, connecting).await.map_err(|_| timed_out("the host did not answer"))?
    })?;
    Ok(Connection::new(runtime, endpoint, connection, send, recv, pacing_bps))
}

fn timed_out(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("{what} within {} s", HANDSHAKE_TIMEOUT.as_secs()))
}

/// Video arrives in bursts of hundreds of packets; the default buffer is
/// enough for most, a larger one costs nothing.
fn grow_receive_buffer(socket: &UdpSocket) {
    use std::os::fd::AsRawFd;
    // SAFETY: a valid socket and a correctly sized option value. Failure
    // leaves the system default in place, which is acceptable.
    unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVBUF,
            &RECEIVE_BUFFER_BYTES as *const libc::c_int as *const libc::c_void,
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
}

#[cfg(test)]
mod bulk_tests;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod lane_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;
