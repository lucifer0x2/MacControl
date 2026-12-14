//! Opening the direct path. One side holds many sockets (the "opener"), the
//! other sends probes from one socket (the "prober").
//!
//! Birthday punch: the opener's NAT gives every socket a random public port.
//! Each socket first sends to the prober's fixed public address, which makes
//! the opener's NAT accept packets from there. The prober then sends to
//! random ports on the opener's public IP until one lands on a mapped port.
//! With 256 sockets and 2048 probes about eight land; the first one wins.
//!
//! When both NATs keep one public port per socket, the same exchange runs
//! with a single opener socket and a known destination.

mod opener;

pub use opener::Opener;

use crate::probe::{Kind, Nonce, Packet};
use std::io;
use std::net::{SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

/// Read timeout of the prober's socket between sends.
const PROBER_POLL: Duration = Duration::from_millis(1);
const CONFIRM_EVERY: Duration = Duration::from_millis(20);
const CONFIRM_FOR: Duration = Duration::from_secs(2);

#[derive(Debug, Clone)]
pub struct ProbePlan {
    /// One probe goes to each, in order.
    pub targets: Vec<SocketAddrV4>,
    /// Average spacing. Probes that are due go out together after a late
    /// wake-up, so a coarse timer costs smoothness, not time.
    pub gap: Duration,
    /// How long to keep listening after the last probe.
    pub linger: Duration,
}

/// Runs the prober's side on `socket`; returns the opener's public address
/// once the pair is confirmed in both directions.
pub fn probe(socket: &UdpSocket, nonce: &Nonce, plan: &ProbePlan) -> io::Result<SocketAddr> {
    let previous_timeout = socket.read_timeout()?;
    socket.set_read_timeout(Some(PROBER_POLL))?;
    let result = find(socket, nonce, plan).and_then(|peer| confirm(socket, nonce, peer));
    socket.set_read_timeout(previous_timeout)?;
    result
}

fn find(socket: &UdpSocket, nonce: &Nonce, plan: &ProbePlan) -> io::Result<SocketAddr> {
    let started = Instant::now();
    let mut sent = 0usize;
    let mut finished_at = None;
    loop {
        let due = (started.elapsed().as_secs_f64() / plan.gap.as_secs_f64().max(1e-6)) as usize + 1;
        while sent < plan.targets.len().min(due) {
            let packet = Packet { kind: Kind::Probe, seq: sent as u32 }.encode(nonce);
            // A refused or unroutable guess is just a miss.
            let _ = socket.send_to(&packet, plan.targets[sent]);
            sent += 1;
        }
        if sent == plan.targets.len() {
            let finished = *finished_at.get_or_insert_with(Instant::now);
            if finished.elapsed() >= plan.linger {
                return Err(io::Error::new(io::ErrorKind::TimedOut, format!("none of {sent} probes was answered")));
            }
        }
        if let Some((Packet { kind: Kind::Ack, .. }, from)) = receive(socket, nonce)? {
            return Ok(from);
        }
    }
}

fn confirm(socket: &UdpSocket, nonce: &Nonce, peer: SocketAddr) -> io::Result<SocketAddr> {
    let started = Instant::now();
    let mut sent = 0u32;
    while started.elapsed() < CONFIRM_FOR {
        if started.elapsed() >= CONFIRM_EVERY * sent {
            socket.send_to(&Packet { kind: Kind::Confirm, seq: sent }.encode(nonce), peer)?;
            sent += 1;
        }
        if let Some((Packet { kind: Kind::Confirmed, .. }, from)) = receive(socket, nonce)? {
            if from == peer {
                return Ok(peer);
            }
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, format!("{peer} answered a probe but did not confirm")))
}

/// One packet of this session, or `None` when the wait ran out or something
/// else arrived.
fn receive(socket: &UdpSocket, nonce: &Nonce) -> io::Result<Option<(Packet, SocketAddr)>> {
    let mut buffer = [0u8; 1500];
    match socket.recv_from(&mut buffer) {
        Ok((len, from)) => Ok(Packet::decode(&buffer[..len], nonce).map(|packet| (packet, from))),
        Err(e) if is_transient(&e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Errors a UDP socket reports for one packet without being broken: nothing
/// to read yet, or an ICMP error for an earlier send.
pub(crate) fn is_transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock
            | io::ErrorKind::TimedOut
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::Interrupted
    )
}

#[cfg(test)]
mod tests;
