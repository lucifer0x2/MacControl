//! The packets the two ends exchange while opening the path.
//!
//! Layout: 3 magic bytes, kind, the 16-byte session nonce from the signalling
//! channel, a `u32` sequence number. The first byte keeps QUIC's "fixed bit"
//! clear, so a straggler that reaches the QUIC endpoint later is discarded
//! there instead of being answered.

pub const NONCE_LEN: usize = 16;
pub const PACKET_LEN: usize = 24;
const MAGIC: [u8; 3] = [0x1f, b'M', b'R'];

pub type Nonce = [u8; NONCE_LEN];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Many-socket side to the single-socket side: creates the NAT mapping.
    /// Not expected to arrive.
    Open = 1,
    /// Single-socket side, to a guessed (or known) port of the other side.
    Probe = 2,
    /// Answer to a probe, from the socket it arrived on.
    Ack = 3,
    /// Single-socket side: "this is the pair we use".
    Confirm = 4,
    /// Answer to a confirm.
    Confirmed = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    pub kind: Kind,
    pub seq: u32,
}

impl Packet {
    pub fn encode(self, nonce: &Nonce) -> [u8; PACKET_LEN] {
        let mut out = [0u8; PACKET_LEN];
        out[0..3].copy_from_slice(&MAGIC);
        out[3] = self.kind as u8;
        out[4..20].copy_from_slice(nonce);
        out[20..24].copy_from_slice(&self.seq.to_be_bytes());
        out
    }

    /// `None` for anything that is not one of this session's packets.
    pub fn decode(data: &[u8], nonce: &Nonce) -> Option<Packet> {
        if data.len() != PACKET_LEN || data[0..3] != MAGIC || data[4..20] != nonce[..] {
            return None;
        }
        let kind = match data[3] {
            1 => Kind::Open,
            2 => Kind::Probe,
            3 => Kind::Ack,
            4 => Kind::Confirm,
            5 => Kind::Confirmed,
            _ => return None,
        };
        Some(Packet { kind, seq: u32::from_be_bytes([data[20], data[21], data[22], data[23]]) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: Nonce = [9; NONCE_LEN];

    #[test]
    fn packets_round_trip() {
        for kind in [Kind::Open, Kind::Probe, Kind::Ack, Kind::Confirm, Kind::Confirmed] {
            let packet = Packet { kind, seq: 0xdead_beef };
            assert_eq!(Packet::decode(&packet.encode(&NONCE), &NONCE), Some(packet));
        }
    }

    #[test]
    fn other_sessions_and_other_traffic_are_ignored() {
        let wire = Packet { kind: Kind::Probe, seq: 1 }.encode(&NONCE);
        assert_eq!(Packet::decode(&wire, &[8; NONCE_LEN]), None);
        assert_eq!(Packet::decode(&wire[..PACKET_LEN - 1], &NONCE), None);
        let mut unknown = wire;
        unknown[3] = 77;
        assert_eq!(Packet::decode(&unknown, &NONCE), None);
    }

    #[test]
    fn the_first_byte_cannot_be_taken_for_quic() {
        // QUIC requires bit 0x40 in the first byte of every packet.
        assert_eq!(MAGIC[0] & 0x40, 0);
    }
}
