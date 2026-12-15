//! Minimal STUN (RFC 5389) binding client: build a request, read the mapped
//! address out of a success response. IPv4 only.

use std::net::{Ipv4Addr, SocketAddrV4};

const MAGIC_COOKIE: u32 = 0x2112_A442;
const BINDING_REQUEST: u16 = 0x0001;
const BINDING_SUCCESS: u16 = 0x0101;
const ATTR_MAPPED: u16 = 0x0001;
const ATTR_XOR_MAPPED: u16 = 0x0020;
const HEADER_LEN: usize = 20;

pub type TransactionId = [u8; 12];

/// Distinct IPs, plus hosts on two ports, so that a mapping that depends on the
/// destination shows up whichever part of the destination it depends on.
pub const DEFAULT_SERVERS: [&str; 6] = [
    "stun.l.google.com:19302",
    "stun1.l.google.com:19302",
    "stun.cloudflare.com:3478",
    "stun.cloudflare.com:53",
    "global.stun.twilio.com:3478",
    "stun.l.google.com:3478",
];

/// Reads `HOST:PORT,HOST:PORT...`, the servers of a test network that has
/// its own (`--stun`). Two at least, as classifying a NAT takes two answers.
pub fn parse_servers(text: &str) -> Result<Vec<String>, String> {
    let servers: Vec<String> = text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
    if let Some(wrong) = servers.iter().find(|server| {
        server.rsplit_once(':').is_none_or(|(host, port)| host.is_empty() || port.parse::<u16>().is_err())
    }) {
        return Err(format!("--stun: {wrong} is not HOST:PORT"));
    }
    if servers.len() < 2 {
        return Err("--stun needs two STUN servers or more, separated by commas".to_string());
    }
    Ok(servers)
}

pub fn binding_request(id: TransactionId) -> [u8; HEADER_LEN] {
    let mut packet = [0u8; HEADER_LEN];
    packet[0..2].copy_from_slice(&BINDING_REQUEST.to_be_bytes());
    packet[4..8].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
    packet[8..20].copy_from_slice(&id);
    packet
}

pub fn is_stun(data: &[u8]) -> bool {
    data.len() >= HEADER_LEN && data[0] < 4 && data[4..8] == MAGIC_COOKIE.to_be_bytes()
}

/// The answer a server gives to a request from `mapped`.
#[cfg(any(test, feature = "loopback"))]
pub fn binding_success(id: TransactionId, mapped: SocketAddrV4) -> Vec<u8> {
    let mut packet = BINDING_SUCCESS.to_be_bytes().to_vec();
    packet.extend(12u16.to_be_bytes());
    packet.extend(MAGIC_COOKIE.to_be_bytes());
    packet.extend(id);
    packet.extend(ATTR_MAPPED.to_be_bytes());
    packet.extend([0, 8, 0, 1]);
    packet.extend(mapped.port().to_be_bytes());
    packet.extend(mapped.ip().octets());
    packet
}

/// The transaction and the mapped address of a binding success; `None` for
/// anything else. Prefers XOR-MAPPED-ADDRESS, falls back to MAPPED-ADDRESS.
pub fn parse_response(data: &[u8]) -> Option<(TransactionId, SocketAddrV4)> {
    if !is_stun(data) || u16::from_be_bytes([data[0], data[1]]) != BINDING_SUCCESS {
        return None;
    }
    let id: TransactionId = data[8..20].try_into().ok()?;
    let declared = u16::from_be_bytes([data[2], data[3]]) as usize;
    let end = data.len().min(HEADER_LEN + declared);
    let mut pos = HEADER_LEN;
    let mut fallback = None;
    while pos + 4 <= end {
        let kind = u16::from_be_bytes([data[pos], data[pos + 1]]);
        let len = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
        let value = data.get(pos + 4..pos + 4 + len)?;
        if len >= 8 && value[1] == 1 {
            let port = u16::from_be_bytes([value[2], value[3]]);
            let ip = u32::from_be_bytes([value[4], value[5], value[6], value[7]]);
            match kind {
                ATTR_XOR_MAPPED => {
                    let ip = Ipv4Addr::from(ip ^ MAGIC_COOKIE);
                    return Some((id, SocketAddrV4::new(ip, port ^ (MAGIC_COOKIE >> 16) as u16)));
                }
                ATTR_MAPPED => fallback = Some(SocketAddrV4::new(Ipv4Addr::from(ip), port)),
                _ => {}
            }
        }
        pos += 4 + len + (4 - len % 4) % 4;
    }
    fallback.map(|addr| (id, addr))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: TransactionId = [7; 12];

    fn response(kind: u16, attributes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&(attributes.len() as u16).to_be_bytes());
        out.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        out.extend_from_slice(&ID);
        out.extend_from_slice(attributes);
        out
    }

    fn attribute(kind: u16, value: &[u8]) -> Vec<u8> {
        let mut out = kind.to_be_bytes().to_vec();
        out.extend_from_slice(&(value.len() as u16).to_be_bytes());
        out.extend_from_slice(value);
        out.resize(out.len() + (4 - value.len() % 4) % 4, 0);
        out
    }

    #[test]
    fn a_request_is_recognised_as_stun_but_is_not_a_response() {
        let request = binding_request(ID);
        assert!(is_stun(&request));
        assert_eq!(parse_response(&request), None);
    }

    #[test]
    fn the_xor_mapped_address_is_decoded() {
        // 203.0.113.9:40000 xored with the cookie.
        let port = 40000u16 ^ 0x2112;
        let ip = u32::from(Ipv4Addr::new(203, 0, 113, 9)) ^ MAGIC_COOKIE;
        let mut value = vec![0, 1];
        value.extend_from_slice(&port.to_be_bytes());
        value.extend_from_slice(&ip.to_be_bytes());
        let packet = response(BINDING_SUCCESS, &attribute(ATTR_XOR_MAPPED, &value));
        assert_eq!(parse_response(&packet), Some((ID, "203.0.113.9:40000".parse().unwrap())));
    }

    #[test]
    fn the_plain_mapped_address_is_used_when_it_is_all_there_is() {
        // An unknown attribute with padding first, to exercise the walk.
        let mut attributes = attribute(0x8022, b"abcde");
        attributes.extend(attribute(ATTR_MAPPED, &[0, 1, 0x1f, 0x90, 198, 51, 100, 7]));
        let packet = response(BINDING_SUCCESS, &attributes);
        assert_eq!(parse_response(&packet), Some((ID, "198.51.100.7:8080".parse().unwrap())));
    }

    #[test]
    fn the_answer_for_tests_reads_back() {
        let mapped = "127.0.0.1:40000".parse().unwrap();
        assert_eq!(parse_response(&binding_success(ID, mapped)), Some((ID, mapped)));
    }

    #[test]
    fn servers_are_read_from_a_list() {
        let read = parse_servers("203.0.113.1:3479, 203.0.113.2:3479,").unwrap();
        assert_eq!(read, ["203.0.113.1:3479", "203.0.113.2:3479"]);
        assert_eq!(parse_servers("stun.example:3478,stun.example:53").unwrap().len(), 2);
        for wrong in ["203.0.113.1:3479", "", "203.0.113.1,203.0.113.2:3479", "a:1,:2", "a:1,b:70000"] {
            assert!(parse_servers(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn errors_and_truncated_packets_give_nothing() {
        assert_eq!(parse_response(&response(0x0111, &[])), None);
        let mut cut = response(BINDING_SUCCESS, &attribute(ATTR_MAPPED, &[0, 1, 0, 80, 1, 2, 3, 4]));
        cut.truncate(cut.len() - 3);
        assert_eq!(parse_response(&cut), None);
        assert!(!is_stun(b"\x1fMR\x02 not stun at all"));
    }
}
