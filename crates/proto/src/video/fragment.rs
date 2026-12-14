//! Byte layout of one datagram of video, and cutting a frame into them.
//!
//! `u8` datagram type, `u32` frame number, `u32` chain start, `u64` capture
//! time, `u8` flags, `u16` fragment index, `u16` fragment count, then the
//! fragment's share of the frame. Every fragment repeats the frame's header,
//! so any one of them tells the viewer that the frame exists and what it is.

use crate::codec::reader::Reader;
use crate::{DecodeError, Message};

const DATAGRAM_VIDEO: u8 = 1;
pub const FRAGMENT_HEADER_LEN: usize = 22;
/// A path that takes less than this per datagram is not one QUIC runs on.
const SMALLEST_DATAGRAM: usize = FRAGMENT_HEADER_LEN + 64;

const FLAG_KEY: u8 = 1;
const FLAG_RECOVERY: u8 = 2;
const FLAG_CONFIRM: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// Needs no other frame. Its bytes start with the stream's configuration
    /// (see `key_body`).
    Key,
    /// Built on a frame the viewer confirmed earlier, not on the frame before
    /// it, so it can be shown after frames were lost.
    Recovery,
    /// Built on the frame before it.
    Delta,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfo {
    /// Counts the frames the encoder produced, without gaps.
    pub number: u32,
    /// The key or recovery frame this frame's chain starts at: every frame
    /// from there to this one is needed to show it. Its own number for those
    /// two kinds.
    pub chain: u32,
    pub capture_us: u64,
    pub kind: FrameKind,
    /// The host wants a `Message::Confirm` once this frame is decoded.
    pub confirm: bool,
}

impl FrameInfo {
    /// Kind and confirm flag as one byte on the wire.
    pub(super) fn flags(&self) -> u8 {
        let kind = match self.kind {
            FrameKind::Key => FLAG_KEY,
            FrameKind::Recovery => FLAG_RECOVERY,
            FrameKind::Delta => 0,
        };
        kind | if self.confirm { FLAG_CONFIRM } else { 0 }
    }

    pub(super) fn kind_of(flags: u8) -> Result<FrameKind, DecodeError> {
        let kind = match flags & (FLAG_KEY | FLAG_RECOVERY) {
            FLAG_KEY => FrameKind::Key,
            FLAG_RECOVERY => FrameKind::Recovery,
            0 => FrameKind::Delta,
            _ => return Err(DecodeError::BadValue("frame kind")),
        };
        if flags & !(FLAG_KEY | FLAG_RECOVERY | FLAG_CONFIRM) != 0 {
            return Err(DecodeError::BadValue("frame flags"));
        }
        Ok(kind)
    }

    /// A header as read off the wire, refused when its chain start cannot be.
    pub(super) fn checked(
        number: u32,
        chain: u32,
        capture_us: u64,
        kind: FrameKind,
        flags: u8,
    ) -> Result<FrameInfo, DecodeError> {
        if (kind == FrameKind::Delta) != (chain < number) || chain > number {
            return Err(DecodeError::BadValue("chain start"));
        }
        Ok(FrameInfo { number, chain, capture_us, kind, confirm: flags & FLAG_CONFIRM != 0 })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fragment<'a> {
    pub info: FrameInfo,
    pub index: u16,
    pub count: u16,
    pub payload: &'a [u8],
}

/// Cuts a frame's bytes into datagrams of at most `max_datagram` bytes.
/// Empty when the frame would need more fragments than the layout can count.
pub fn split(info: &FrameInfo, body: &[u8], max_datagram: usize) -> Vec<Vec<u8>> {
    let room = max_datagram.max(SMALLEST_DATAGRAM) - FRAGMENT_HEADER_LEN;
    let count = body.len().div_ceil(room).max(1);
    let Ok(count) = u16::try_from(count) else { return Vec::new() };
    let flags = info.flags();
    (0..count)
        .map(|index| {
            let start = index as usize * room;
            let payload = &body[start.min(body.len())..(start + room).min(body.len())];
            let mut out = Vec::with_capacity(FRAGMENT_HEADER_LEN + payload.len());
            out.push(DATAGRAM_VIDEO);
            out.extend(info.number.to_be_bytes());
            out.extend(info.chain.to_be_bytes());
            out.extend(info.capture_us.to_be_bytes());
            out.push(flags);
            out.extend(index.to_be_bytes());
            out.extend(count.to_be_bytes());
            out.extend(payload);
            out
        })
        .collect()
}

pub fn parse(datagram: &[u8]) -> Result<Fragment<'_>, DecodeError> {
    let mut r = Reader { buf: datagram };
    match r.u8().map_err(|_| DecodeError::Empty)? {
        DATAGRAM_VIDEO => {}
        other => return Err(DecodeError::UnknownType(other)),
    }
    let (number, chain, capture_us, flags) = (r.u32()?, r.u32()?, r.u64()?, r.u8()?);
    let (index, count) = (r.u16()?, r.u16()?);
    let kind = FrameInfo::kind_of(flags)?;
    if index >= count {
        return Err(DecodeError::BadValue("fragment index"));
    }
    let info = FrameInfo::checked(number, chain, capture_us, kind, flags)?;
    Ok(Fragment { info, index, count, payload: r.rest() })
}

/// The bytes of a key frame: the stream's `VideoConfig`, then the access unit.
pub fn key_body(config: &Message, access_unit: &[u8]) -> Vec<u8> {
    let mut out = config.encode();
    out.extend(access_unit);
    out
}

/// The reverse of `key_body`.
pub fn split_key_body(body: &[u8]) -> Result<(Message, &[u8]), DecodeError> {
    let mut r = Reader { buf: body };
    let len = r.u32()? as usize;
    let config = Message::decode(r.take(len)?)?;
    match config {
        Message::VideoConfig { .. } => Ok((config, r.rest())),
        _ => Err(DecodeError::BadValue("key frame configuration")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: FrameKind) -> FrameInfo {
        let chain = if kind == FrameKind::Delta { 4 } else { 9 };
        FrameInfo { number: 9, chain, capture_us: 1_234_567, kind, confirm: true }
    }

    #[test]
    fn a_frame_is_cut_and_every_fragment_reads_back() {
        let body: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
        for kind in [FrameKind::Key, FrameKind::Recovery, FrameKind::Delta] {
            let datagrams = split(&info(kind), &body, 1022);
            assert_eq!(datagrams.len(), 3);
            let mut joined: Vec<u8> = Vec::new();
            for (index, datagram) in datagrams.iter().enumerate() {
                assert!(datagram.len() <= 1022);
                let fragment = parse(datagram).unwrap();
                assert_eq!((fragment.info, fragment.index, fragment.count), (info(kind), index as u16, 3));
                joined.extend(fragment.payload);
            }
            assert_eq!(joined, body);
        }
    }

    #[test]
    fn an_empty_frame_is_one_empty_fragment() {
        let plain = FrameInfo { confirm: false, ..info(FrameKind::Delta) };
        let datagrams = split(&plain, &[], 1200);
        assert_eq!(datagrams.len(), 1);
        let fragment = parse(&datagrams[0]).unwrap();
        assert_eq!((fragment.count, fragment.payload.len(), fragment.info), (1, 0, plain));
    }

    #[test]
    fn a_frame_that_fills_its_fragments_exactly_gets_no_empty_one() {
        let datagrams = split(&info(FrameKind::Delta), &[7; 2000], 1000 + FRAGMENT_HEADER_LEN);
        assert_eq!(datagrams.len(), 2);
        assert!(datagrams.iter().all(|d| d.len() == 1000 + FRAGMENT_HEADER_LEN));
    }

    #[test]
    fn a_tiny_limit_still_makes_progress_and_a_huge_frame_is_refused() {
        assert_eq!(split(&info(FrameKind::Delta), &[1; 640], 3).len(), 10);
        assert!(split(&info(FrameKind::Delta), &vec![0; 64 * 70_000], 3).is_empty());
    }

    #[test]
    fn malformed_datagrams_are_rejected() {
        let good = split(&info(FrameKind::Delta), &[1, 2, 3], 1200).remove(0);
        assert_eq!(parse(&[]), Err(DecodeError::Empty));
        assert_eq!(parse(&[9, 1]), Err(DecodeError::UnknownType(9)));
        for cut in 1..FRAGMENT_HEADER_LEN {
            assert_eq!(parse(&good[..cut]), Err(DecodeError::Truncated));
        }
        let change = |at: usize, to: u8| {
            let mut bad = good.clone();
            bad[at] = to;
            parse(&bad).map(|_| ())
        };
        assert_eq!(change(17, FLAG_KEY | FLAG_RECOVERY), Err(DecodeError::BadValue("frame kind")));
        assert_eq!(change(17, 0x80), Err(DecodeError::BadValue("frame flags")));
        assert_eq!(change(19, 1), Err(DecodeError::BadValue("fragment index")));
        // A delta frame cannot start its own chain, a key frame cannot build on another.
        assert_eq!(change(8, 9), Err(DecodeError::BadValue("chain start")));
        assert_eq!(change(17, FLAG_KEY), Err(DecodeError::BadValue("chain start")));
    }

    #[test]
    fn a_key_frame_carries_its_configuration() {
        let config = Message::VideoConfig { width: 8, height: 6, fps: 30, parameter_sets: vec![vec![1, 2], vec![3]] };
        let body = key_body(&config, &[9, 9, 9]);
        assert_eq!(split_key_body(&body), Ok((config, &[9u8, 9, 9][..])));
        assert!(split_key_body(&body[..5]).is_err());
        let wrong = key_body(&Message::RequestKeyframe, &[1]);
        assert_eq!(split_key_body(&wrong), Err(DecodeError::BadValue("key frame configuration")));
    }
}
