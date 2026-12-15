//! Byte layout of one datagram of video, and cutting a frame into them.
//!
//! `u8` datagram type, `u32` frame number, `u32` chain start, `u64` capture
//! time, `u8` flags, `u16` fragment index, `u16` fragment count, then the
//! fragment's share of the frame. Every fragment repeats the frame's header,
//! so any one of them tells the viewer that the frame exists and what it is.

use crate::codec::reader::Reader;
use crate::{DecodeError, Message, ViewKey};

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
    split_behind(&[], info, body, max_datagram)
}

/// `split` for a session with views: every datagram starts with the view's
/// prefix (see `ViewKey::split_prefix`), which `max_datagram` has to hold too.
pub fn split_in_view(key: ViewKey, info: &FrameInfo, body: &[u8], max_datagram: usize) -> Vec<Vec<u8>> {
    split_behind(&key.prefix(), info, body, max_datagram)
}

fn split_behind(prefix: &[u8], info: &FrameInfo, body: &[u8], max_datagram: usize) -> Vec<Vec<u8>> {
    let before = prefix.len() + FRAGMENT_HEADER_LEN;
    let room = max_datagram.max(prefix.len() + SMALLEST_DATAGRAM) - before;
    let count = body.len().div_ceil(room).max(1);
    let Ok(count) = u16::try_from(count) else { return Vec::new() };
    let flags = info.flags();
    (0..count)
        .map(|index| {
            let start = index as usize * room;
            let payload = &body[start.min(body.len())..(start + room).min(body.len())];
            let mut out = Vec::with_capacity(before + payload.len());
            out.extend(prefix);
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
mod tests;
