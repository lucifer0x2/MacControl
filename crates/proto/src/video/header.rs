//! Byte layout of a video frame that travels on a stream of its own.
//!
//! `u32` frame number, `u32` chain start, `u64` capture time, `u8` flags,
//! `u32` length of the frame's bytes, then those bytes. The stream ends after
//! them. A key frame's bytes start with its `VideoConfig`, as in a datagram
//! (see `fragment::key_body`).

use super::fragment::FrameInfo;
use crate::codec::reader::Reader;
use crate::DecodeError;

pub const STREAM_HEADER_LEN: usize = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamHeader {
    pub info: FrameInfo,
    /// How many bytes of the frame follow the header.
    pub body_len: u32,
}

impl StreamHeader {
    pub fn encode(&self) -> [u8; STREAM_HEADER_LEN] {
        let mut out = [0u8; STREAM_HEADER_LEN];
        out[0..4].copy_from_slice(&self.info.number.to_be_bytes());
        out[4..8].copy_from_slice(&self.info.chain.to_be_bytes());
        out[8..16].copy_from_slice(&self.info.capture_us.to_be_bytes());
        out[16] = self.info.flags();
        out[17..21].copy_from_slice(&self.body_len.to_be_bytes());
        out
    }

    /// Reads the header off the first `STREAM_HEADER_LEN` bytes of a stream.
    pub fn parse(bytes: &[u8]) -> Result<StreamHeader, DecodeError> {
        let mut r = Reader { buf: bytes };
        let (number, chain, capture_us, flags) = (r.u32()?, r.u32()?, r.u64()?, r.u8()?);
        let body_len = r.u32()?;
        let kind = FrameInfo::kind_of(flags)?;
        let info = FrameInfo::checked(number, chain, capture_us, kind, flags)?;
        Ok(StreamHeader { info, body_len })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::FrameKind;

    fn header(kind: FrameKind) -> StreamHeader {
        let chain = if kind == FrameKind::Delta { 4 } else { 9 };
        let info = FrameInfo { number: 9, chain, capture_us: 1_234_567, kind, confirm: kind != FrameKind::Delta };
        StreamHeader { info, body_len: 83_000 }
    }

    #[test]
    fn a_header_reads_back() {
        for kind in [FrameKind::Key, FrameKind::Recovery, FrameKind::Delta] {
            let bytes = header(kind).encode();
            assert_eq!(StreamHeader::parse(&bytes), Ok(header(kind)));
            // What follows the header is not its business.
            let mut longer = bytes.to_vec();
            longer.extend([7; 40]);
            assert_eq!(StreamHeader::parse(&longer), Ok(header(kind)));
        }
    }

    #[test]
    fn malformed_headers_are_rejected() {
        let good = header(FrameKind::Delta).encode();
        for cut in 0..STREAM_HEADER_LEN {
            assert_eq!(StreamHeader::parse(&good[..cut]), Err(DecodeError::Truncated));
        }
        let change = |at: usize, to: u8| {
            let mut bad = good;
            bad[at] = to;
            StreamHeader::parse(&bad).map(|_| ())
        };
        assert_eq!(change(16, 3), Err(DecodeError::BadValue("frame kind")));
        assert_eq!(change(16, 0x80), Err(DecodeError::BadValue("frame flags")));
        // A delta frame cannot start its own chain, a key frame cannot build on another.
        assert_eq!(change(7, 9), Err(DecodeError::BadValue("chain start")));
        assert_eq!(change(16, 1), Err(DecodeError::BadValue("chain start")));
    }
}
