//! A direct, encrypted connection between two Macs that both sit behind NAT.
//!
//! The two ends first talk over a signalling channel they already trust (ssh):
//! they classify their NATs with STUN, open a UDP path with a birthday punch
//! and exchange a certificate fingerprint and a token. QUIC then runs on the
//! punched socket and supplies encryption, pacing and loss recovery.
//!
//! The viewer calls [`offer`], the host [`answer`]; both get a [`Connection`]
//! whose reader and writer block like a socket's, with unreliable datagrams,
//! a stream per frame and a way for large data nobody waits for next to them.

mod bulk;
mod congestion;
mod conn;
mod datagram;
mod frames;
pub mod local;
mod nat;
mod pacer;
mod path;
mod probe;
mod punch;
mod quic;
mod random;
pub mod realtime;
mod secure;
mod signal;
pub mod ssh;
mod stun;

pub use bulk::{BulkReader, BulkWriter};
pub use congestion::Algorithm;
pub use conn::{Connection, Handle, PathReport, Reader, Writer};
pub use datagram::Datagrams;
pub use frames::{FrameEvent, FrameReceiver, FrameStreams, Sent};
pub use path::PathOptions;
pub use quic::Tuning;
pub use signal::Channel;

use path::Side;
use signal::{Signal, VERSION};
use std::io;
use std::time::Duration;

const HELLO_WAIT: Duration = Duration::from_secs(15);
const READY_WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub path: PathOptions,
    pub tuning: Tuning,
}

/// Viewer side. `log` receives one line per step.
pub fn offer(mut channel: Channel, options: &Options, log: &dyn Fn(&str)) -> io::Result<Connection> {
    let result = offer_steps(&mut channel, options, log);
    if let Err(error) = &result {
        channel.fail(error);
    }
    result
}

fn offer_steps(channel: &mut Channel, options: &Options, log: &dyn Fn(&str)) -> io::Result<Connection> {
    let (nonce, token) = (random::bytes(), random::bytes());
    channel.send(&Signal::Offer { version: VERSION, nonce, token })?;
    let fingerprint = match channel.receive(HELLO_WAIT, "answer")? {
        Signal::Answer { version: VERSION, fingerprint } => fingerprint,
        Signal::Answer { version, .. } => return Err(version_mismatch(version)),
        _ => return Err(io::Error::other("expected the host's answer")),
    };
    let (socket, peer) = path::open(channel, Side::Viewer, &nonce, &options.path, log)?;
    log(&format!("direct path to {peer}"));
    // The host says so once it listens; connecting earlier only costs retries.
    let Signal::Path { .. } = channel.receive(READY_WAIT, "ready signal")? else {
        return Err(io::Error::other("expected the host to report its path"));
    };
    quic::dial(socket, peer, fingerprint, token, options.tuning)
}

/// Host side.
pub fn answer(mut channel: Channel, options: &Options, log: &dyn Fn(&str)) -> io::Result<Connection> {
    let result = answer_steps(&mut channel, options, log);
    if let Err(error) = &result {
        channel.fail(error);
    }
    result
}

fn answer_steps(channel: &mut Channel, options: &Options, log: &dyn Fn(&str)) -> io::Result<Connection> {
    let (nonce, token) = match channel.receive(HELLO_WAIT, "offer")? {
        Signal::Offer { version: VERSION, nonce, token } => (nonce, token),
        Signal::Offer { version, .. } => return Err(version_mismatch(version)),
        _ => return Err(io::Error::other("expected the viewer's offer")),
    };
    let identity = secure::Identity::generate()?;
    channel.send(&Signal::Answer { version: VERSION, fingerprint: identity.fingerprint() })?;
    let (socket, peer) = path::open(channel, Side::Host, &nonce, &options.path, log)?;
    log(&format!("direct path to {peer}"));
    quic::serve(socket, identity, token, options.tuning, || channel.send(&Signal::Path { peer }))
}

fn version_mismatch(theirs: u32) -> io::Error {
    io::Error::other(format!("the other side speaks signalling version {theirs}, this side {VERSION}"))
}
