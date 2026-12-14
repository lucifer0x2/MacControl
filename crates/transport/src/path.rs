//! Opening the direct path: both ends classify their NAT, tell each other,
//! take the role that follows from the two answers and run the punch.

use crate::nat::{self, Mapping, Nat};
use crate::probe::Nonce;
use crate::punch::{self, Opener, ProbePlan};
use crate::random::Quick;
use crate::signal::{Channel, Signal};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

const SIGNAL_WAIT: Duration = Duration::from_secs(15);
const GUESS_GAP: Duration = Duration::from_millis(2);
const GUESS_LINGER: Duration = Duration::from_secs(1);
const KNOWN_PROBES: usize = 40;
const KNOWN_GAP: Duration = Duration::from_millis(100);
/// On top of the time the prober needs for all its probes.
const OPENER_MARGIN: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub struct PathOptions {
    /// Sockets opened by the side whose NAT maps per destination.
    pub sockets: usize,
    /// Ports guessed by the other side.
    pub probes: usize,
    pub port_range: (u16, u16),
    pub stun_servers: Vec<String>,
}

impl Default for PathOptions {
    fn default() -> Self {
        PathOptions {
            sockets: 256,
            probes: 2048,
            port_range: (1024, 65535),
            stun_servers: crate::stun::DEFAULT_SERVERS.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// Which end this is; only used to break the tie when both NATs are easy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Viewer,
    Host,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Hold `sockets` sockets (`None`: the one whose address STUN reported).
    Open {
        fresh_sockets: bool,
    },
    Probe {
        guess_ports: bool,
    },
}

fn role(side: Side, mine: Mapping, theirs: Mapping) -> io::Result<Role> {
    use Mapping::{Dependent, Independent};
    match (mine, theirs) {
        (Dependent, Dependent) => Err(io::Error::other(
            "both NATs choose a new public port per destination, so neither side can be reached directly",
        )),
        (Dependent, Independent) => Ok(Role::Open { fresh_sockets: true }),
        (Independent, Dependent) => Ok(Role::Probe { guess_ports: true }),
        (Independent, Independent) => Ok(match side {
            Side::Host => Role::Open { fresh_sockets: false },
            Side::Viewer => Role::Probe { guess_ports: false },
        }),
    }
}

/// Returns the socket to use from now on and the other side's public address.
pub fn open(
    channel: &mut Channel,
    side: Side,
    nonce: &Nonce,
    options: &PathOptions,
    log: &dyn Fn(&str),
) -> io::Result<(UdpSocket, SocketAddr)> {
    let main = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let mine = nat::classify(&main, &options.stun_servers)?;
    channel.send(&Signal::Nat(mine))?;
    let Signal::Nat(theirs) = channel.receive(SIGNAL_WAIT, "NAT report")? else {
        return Err(io::Error::other("expected the other side's NAT report"));
    };
    log(&format!("NAT here: {:?} at {}; there: {:?} at {}", mine.mapping, mine.mapped, theirs.mapping, theirs.mapped));
    match role(side, mine.mapping, theirs.mapping)? {
        Role::Open { fresh_sockets } => {
            let opener = if fresh_sockets { Opener::bind(options.sockets)? } else { Opener::single(main) };
            opener.open(nonce, theirs.mapped);
            channel.send(&Signal::Opened { sockets: if fresh_sockets { options.sockets as u32 } else { 1 } })?;
            let wait = plan(theirs, mine, fresh_sockets, options).duration() + OPENER_MARGIN;
            opener.wait(nonce, *theirs.mapped.ip(), wait)
        }
        Role::Probe { guess_ports } => {
            let Signal::Opened { sockets } = channel.receive(SIGNAL_WAIT, "open sockets")? else {
                return Err(io::Error::other("expected the other side to open its sockets"));
            };
            let plan = plan(mine, theirs, guess_ports, options);
            log(&format!("probing {} ports for {sockets} sockets", plan.targets.len()));
            let peer = punch::probe(&main, nonce, &plan)?;
            Ok((main, peer))
        }
    }
}

/// The prober's plan; both sides compute it, the opener to know how long to wait.
fn plan(_prober: Nat, opener: Nat, guess_ports: bool, options: &PathOptions) -> ProbePlan {
    if guess_ports {
        let (low, high) = options.port_range;
        let ports = Quick::new().sample(low, high, options.probes);
        let targets = ports.into_iter().map(|port| SocketAddrV4::new(*opener.mapped.ip(), port)).collect();
        ProbePlan { targets, gap: GUESS_GAP, linger: GUESS_LINGER }
    } else {
        ProbePlan { targets: vec![opener.mapped; KNOWN_PROBES], gap: KNOWN_GAP, linger: GUESS_LINGER }
    }
}

impl ProbePlan {
    fn duration(&self) -> Duration {
        self.gap * self.targets.len() as u32 + self.linger
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Mapping::{Dependent, Independent};

    #[test]
    fn the_side_with_the_unpredictable_nat_opens_many_sockets() {
        for side in [Side::Host, Side::Viewer] {
            assert_eq!(role(side, Dependent, Independent).unwrap(), Role::Open { fresh_sockets: true });
            assert_eq!(role(side, Independent, Dependent).unwrap(), Role::Probe { guess_ports: true });
        }
    }

    #[test]
    fn two_easy_nats_use_one_known_socket_with_the_host_opening() {
        assert_eq!(role(Side::Host, Independent, Independent).unwrap(), Role::Open { fresh_sockets: false });
        assert_eq!(role(Side::Viewer, Independent, Independent).unwrap(), Role::Probe { guess_ports: false });
    }

    #[test]
    fn two_unpredictable_nats_cannot_be_punched() {
        assert!(role(Side::Host, Dependent, Dependent).is_err());
    }

    #[test]
    fn the_two_ends_always_take_opposite_roles() {
        for (host, viewer) in [(Dependent, Independent), (Independent, Dependent), (Independent, Independent)] {
            let host_opens = matches!(role(Side::Host, host, viewer).unwrap(), Role::Open { .. });
            let viewer_opens = matches!(role(Side::Viewer, viewer, host).unwrap(), Role::Open { .. });
            assert_ne!(host_opens, viewer_opens);
        }
    }

    #[test]
    fn a_guessing_plan_covers_distinct_ports_of_the_openers_address() {
        let opener = Nat { mapping: Dependent, mapped: "203.0.113.9:4000".parse().unwrap() };
        let options = PathOptions { probes: 100, ..PathOptions::default() };
        let plan = plan(opener, opener, true, &options);
        assert_eq!(plan.targets.len(), 100);
        assert!(plan.targets.iter().all(|t| t.ip().octets() == [203, 0, 113, 9] && t.port() >= 1024));
        assert_eq!(plan.duration(), Duration::from_millis(200) + GUESS_LINGER);
    }
}
