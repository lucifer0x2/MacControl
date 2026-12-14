//! How the NAT in front of this machine maps a socket, learned from STUN.

use crate::random;
use crate::stun::{self, TransactionId};
use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const ROUNDS: usize = 3;
const ROUND_WAIT: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mapping {
    /// One public address for the socket whatever the destination: the other
    /// side can be told where to send.
    Independent,
    /// A different public port per destination: the port the other side
    /// would have to send to cannot be learned from STUN, only guessed.
    Dependent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nat {
    pub mapping: Mapping,
    /// The socket's public address as the first answering server saw it. With
    /// a dependent mapping only its IP is meaningful.
    pub mapped: SocketAddrV4,
}

/// Asks every server from `socket` and compares the answers. Needs answers
/// from at least two destinations to tell the mappings apart.
pub fn classify(socket: &UdpSocket, servers: &[String]) -> io::Result<Nat> {
    let mut destinations: Vec<SocketAddrV4> = Vec::new();
    for server in servers {
        if let Some(addr) = resolve(server) {
            if !destinations.contains(&addr) {
                destinations.push(addr);
            }
        }
    }
    let mut answers: HashMap<SocketAddrV4, SocketAddrV4> = HashMap::new();
    let previous_timeout = socket.read_timeout()?;
    for _ in 0..ROUNDS {
        let mut pending: HashMap<TransactionId, SocketAddrV4> = HashMap::new();
        for dest in destinations.iter().filter(|d| !answers.contains_key(d)) {
            let id: TransactionId = random::bytes();
            if socket.send_to(&stun::binding_request(id), dest).is_ok() {
                pending.insert(id, *dest);
            }
        }
        collect(socket, &mut pending, &mut answers)?;
        if answers.len() == destinations.len() {
            break;
        }
    }
    socket.set_read_timeout(previous_timeout)?;
    judge(&destinations, &answers)
}

fn collect(
    socket: &UdpSocket,
    pending: &mut HashMap<TransactionId, SocketAddrV4>,
    answers: &mut HashMap<SocketAddrV4, SocketAddrV4>,
) -> io::Result<()> {
    let deadline = Instant::now() + ROUND_WAIT;
    let mut buffer = [0u8; 1500];
    while !pending.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        socket.set_read_timeout(Some(left))?;
        match socket.recv_from(&mut buffer) {
            Ok((len, _)) => {
                if let Some((id, mapped)) = stun::parse_response(&buffer[..len]) {
                    if let Some(dest) = pending.remove(&id) {
                        answers.insert(dest, mapped);
                    }
                }
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn judge(destinations: &[SocketAddrV4], answers: &HashMap<SocketAddrV4, SocketAddrV4>) -> io::Result<Nat> {
    // In the order the servers were given, so the result does not depend on
    // which answer happened to arrive first.
    let seen: Vec<SocketAddrV4> = destinations.iter().filter_map(|d| answers.get(d).copied()).collect();
    if seen.len() < 2 {
        return Err(io::Error::other(format!(
            "{} of {} STUN servers answered; two are needed to classify the NAT",
            seen.len(),
            destinations.len()
        )));
    }
    let mapping = if seen.iter().all(|m| *m == seen[0]) { Mapping::Independent } else { Mapping::Dependent };
    Ok(Nat { mapping, mapped: seen[0] })
}

fn resolve(server: &str) -> Option<SocketAddrV4> {
    server.to_socket_addrs().ok()?.find_map(|addr| match addr {
        SocketAddr::V4(v4) => Some(v4),
        SocketAddr::V6(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(text: &str) -> SocketAddrV4 {
        text.parse().unwrap()
    }

    #[test]
    fn one_public_address_for_all_destinations_is_independent() {
        let destinations = [addr("1.1.1.1:3478"), addr("2.2.2.2:3478"), addr("2.2.2.2:53")];
        let answers = destinations.iter().map(|d| (*d, addr("9.9.9.9:5000"))).collect();
        let nat = judge(&destinations, &answers).unwrap();
        assert_eq!(nat, Nat { mapping: Mapping::Independent, mapped: addr("9.9.9.9:5000") });
    }

    #[test]
    fn a_port_that_changes_with_the_destination_is_dependent() {
        let destinations = [addr("1.1.1.1:3478"), addr("2.2.2.2:3478")];
        let answers = HashMap::from([(destinations[0], addr("9.9.9.9:5000")), (destinations[1], addr("9.9.9.9:6123"))]);
        let nat = judge(&destinations, &answers).unwrap();
        assert_eq!(nat.mapping, Mapping::Dependent);
        assert_eq!(nat.mapped.ip().octets(), [9, 9, 9, 9]);
    }

    #[test]
    fn a_single_answer_is_not_enough() {
        let destinations = [addr("1.1.1.1:3478"), addr("2.2.2.2:3478")];
        let answers = HashMap::from([(destinations[1], addr("9.9.9.9:5000"))]);
        assert!(judge(&destinations, &answers).is_err());
    }
}
