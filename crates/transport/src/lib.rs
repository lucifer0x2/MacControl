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
//! [`Views`] says whether it is to carry several pictures side by side.

mod bulk;
mod congestion;
mod conn;
mod datagram;
mod frames;
pub mod local;
#[cfg(any(test, feature = "loopback"))]
pub mod loopback;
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
mod views;

pub use bulk::{BulkReader, BulkWriter};
pub use congestion::Algorithm;
pub use conn::{Connection, Handle, PathReport, Reader, Writer};
pub use datagram::Datagrams;
pub use frames::{FrameEvent, FrameLane, FrameReceiver, FrameStreams, Sent};
pub use path::PathOptions;
pub use quic::Tuning;
pub use signal::Channel;
pub use stun::parse_servers as parse_stun_servers;
pub use views::{Views, ViewsMissing};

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
    pub views: Views,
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
    channel.send(&Signal::Offer { version: VERSION, nonce, token, views: options.views.offered() })?;
    let (fingerprint, theirs) = match channel.receive(HELLO_WAIT, "answer")? {
        Signal::Answer { version: VERSION, fingerprint, views } => (fingerprint, views),
        Signal::Answer { version, .. } => return Err(version_mismatch(version)),
        _ => return Err(io::Error::other("expected the host's answer")),
    };
    let views = options.views.agreed(theirs)?;
    let (socket, peer) = path::open(channel, Side::Viewer, &nonce, &options.path, log)?;
    log(&format!("direct path to {peer}"));
    // The host says so once it listens; connecting earlier only costs retries.
    let Signal::Path { .. } = channel.receive(READY_WAIT, "ready signal")? else {
        return Err(io::Error::other("expected the host to report its path"));
    };
    Ok(quic::dial(socket, peer, fingerprint, token, options.tuning)?.with_views(views))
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
    let (nonce, token, theirs) = match channel.receive(HELLO_WAIT, "offer")? {
        Signal::Offer { version: VERSION, nonce, token, views } => (nonce, token, views),
        Signal::Offer { version, .. } => return Err(version_mismatch(version)),
        _ => return Err(io::Error::other("expected the viewer's offer")),
    };
    let views = options.views.agreed(theirs)?;
    let identity = secure::Identity::generate()?;
    channel.send(&Signal::Answer { version: VERSION, fingerprint: identity.fingerprint(), views })?;
    let (socket, peer) = path::open(channel, Side::Host, &nonce, &options.path, log)?;
    log(&format!("direct path to {peer}"));
    let connection = quic::serve(socket, identity, token, options.tuning, || channel.send(&Signal::Path { peer }))?;
    Ok(connection.with_views(views))
}

fn version_mismatch(theirs: u32) -> io::Error {
    io::Error::other(format!("the other side speaks signalling version {theirs}, this side {VERSION}"))
}
