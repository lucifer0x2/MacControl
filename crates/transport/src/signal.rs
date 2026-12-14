//! What the two ends tell each other before the direct path exists.
//!
//! One line of text per message, `verb key=value ...`, over any ordered byte
//! channel that is already authenticated and private (in practice ssh). The
//! secrets of the session travel here, so the channel is its root of trust.

mod channel;

pub use channel::{Channel, Hold};

use crate::nat::{Mapping, Nat};
use crate::probe::Nonce;
use crate::random::{from_hex, to_hex};
use std::net::{SocketAddr, SocketAddrV4};

pub const VERSION: u32 = 1;
pub const TOKEN_LEN: usize = 32;
pub const FINGERPRINT_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// Viewer first. `nonce` marks the punch packets of this session; `token`
    /// is what the viewer will present inside the encrypted connection.
    Offer { version: u32, nonce: Nonce, token: [u8; TOKEN_LEN] },
    /// Host's reply. `fingerprint` is the SHA-256 of the certificate the
    /// host's end of the encrypted connection will present.
    Answer { version: u32, fingerprint: [u8; FINGERPRINT_LEN] },
    /// Each side, once it has asked the STUN servers.
    Nat(Nat),
    /// The side with many sockets: they are open and waiting for probes.
    Opened { sockets: u32 },
    /// Each side, once it holds a working socket pair; `peer` is the other
    /// side's public address as seen from here. The host sends it only when
    /// it is ready to accept the encrypted connection.
    Path { peer: SocketAddr },
    /// Either side giving up; free text.
    Fail(String),
}

impl Signal {
    pub fn encode(&self) -> String {
        match self {
            Signal::Offer { version, nonce, token } => {
                format!("offer v={version} nonce={} token={}", to_hex(nonce), to_hex(token))
            }
            Signal::Answer { version, fingerprint } => format!("answer v={version} cert={}", to_hex(fingerprint)),
            Signal::Nat(nat) => {
                let mapping = match nat.mapping {
                    Mapping::Independent => "independent",
                    Mapping::Dependent => "dependent",
                };
                format!("nat mapping={mapping} addr={}", nat.mapped)
            }
            Signal::Opened { sockets } => format!("opened sockets={sockets}"),
            Signal::Path { peer } => format!("path peer={peer}"),
            Signal::Fail(reason) => format!("fail {}", reason.replace(['\n', '\r'], " ")),
        }
    }

    /// `None` for a line that is not a message, such as a shell banner.
    pub fn decode(line: &str) -> Option<Signal> {
        let line = line.trim();
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let field = |key: &str| {
            rest.split(' ').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
        };
        Some(match verb {
            "offer" => Signal::Offer {
                version: field("v")?.parse().ok()?,
                nonce: from_hex(field("nonce")?)?,
                token: from_hex(field("token")?)?,
            },
            "answer" => Signal::Answer { version: field("v")?.parse().ok()?, fingerprint: from_hex(field("cert")?)? },
            "nat" => {
                let mapping = match field("mapping")? {
                    "independent" => Mapping::Independent,
                    "dependent" => Mapping::Dependent,
                    _ => return None,
                };
                Signal::Nat(Nat { mapping, mapped: field("addr")?.parse::<SocketAddrV4>().ok()? })
            }
            "opened" => Signal::Opened { sockets: field("sockets")?.parse().ok()? },
            "path" => Signal::Path { peer: field("peer")?.parse().ok()? },
            "fail" => Signal::Fail(rest.to_string()),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_round_trips() {
        let messages = [
            Signal::Offer { version: VERSION, nonce: [0xab; 16], token: [0x01; TOKEN_LEN] },
            Signal::Answer { version: VERSION, fingerprint: [0xfe; FINGERPRINT_LEN] },
            Signal::Nat(Nat { mapping: Mapping::Independent, mapped: "203.0.113.9:40000".parse().unwrap() }),
            Signal::Nat(Nat { mapping: Mapping::Dependent, mapped: "198.51.100.7:1".parse().unwrap() }),
            Signal::Opened { sockets: 256 },
            Signal::Path { peer: "203.0.113.9:40000".parse().unwrap() },
            Signal::Fail("no probe reached any socket".into()),
        ];
        for message in messages {
            let line = message.encode();
            assert!(!line.contains('\n'));
            assert_eq!(Signal::decode(&line), Some(message), "{line}");
        }
    }

    #[test]
    fn a_failure_text_stays_on_one_line() {
        let line = Signal::Fail("first\nsecond".into()).encode();
        assert_eq!(Signal::decode(&line), Some(Signal::Fail("first second".into())));
    }

    #[test]
    fn noise_and_damaged_lines_are_not_messages() {
        for line in
            ["", "Last login: Thu Dec  3", "offer v=1 nonce=zz token=00", "nat mapping=odd addr=1.2.3.4:5", "path"]
        {
            assert_eq!(Signal::decode(line), None, "{line:?}");
        }
    }
}
