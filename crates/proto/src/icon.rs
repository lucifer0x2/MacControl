//! An app's icon on its way to the viewer, checked on both sides before
//! anything decodes it.

use crate::DecodeError;
use std::fmt;

/// The longest PNG, in bytes.
pub const MAX_ICON_LEN: usize = 128 * 1024;
/// The largest width and height, in pixels.
pub const MAX_ICON_SIDE: u32 = 256;

const SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";
/// The first chunk: its length, which is always 13, and its type.
const HEADER_CHUNK: [u8; 8] = *b"\0\0\0\x0dIHDR";
/// Signature, then the header chunk with its 13 bytes and its checksum.
const SHORTEST: usize = 8 + 8 + 13 + 4;

/// A PNG that says it is small. Only its start is looked at, so decoding it can
/// still fail.
#[derive(Clone, PartialEq, Eq)]
pub struct AppIcon {
    png: Vec<u8>,
}

impl AppIcon {
    pub fn new(png: Vec<u8>) -> Result<AppIcon, DecodeError> {
        check(&png)?;
        Ok(AppIcon { png })
    }

    pub(crate) fn copy_from(png: &[u8]) -> Result<AppIcon, DecodeError> {
        check(png)?;
        Ok(AppIcon { png: png.to_vec() })
    }

    pub fn png(&self) -> &[u8] {
        &self.png
    }
}

fn check(png: &[u8]) -> Result<(), DecodeError> {
    if png.len() > MAX_ICON_LEN {
        return Err(DecodeError::BadValue("icon length"));
    }
    if png.len() < SHORTEST || png[..8] != SIGNATURE || png[8..16] != HEADER_CHUNK {
        return Err(DecodeError::BadValue("icon format"));
    }
    let side = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    if ![side(16), side(20)].iter().all(|side| (1..=MAX_ICON_SIDE).contains(side)) {
        return Err(DecodeError::BadValue("icon size"));
    }
    Ok(())
}

impl fmt::Debug for AppIcon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AppIcon({} bytes)", self.png.len())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The start of a PNG of this size, followed by `rest` bytes.
    pub(crate) fn png(width: u32, height: u32, rest: usize) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        out.extend(HEADER_CHUNK);
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([8, 6, 0, 0, 0, 1, 2, 3, 4]);
        out.resize(out.len() + rest, 73);
        out
    }

    #[test]
    fn icons_within_the_limits_are_taken_as_they_are() {
        for png in [png(1, 1, 0), png(256, 256, MAX_ICON_LEN - SHORTEST)] {
            assert_eq!(AppIcon::new(png.clone()).unwrap().png(), png);
        }
    }

    #[test]
    fn icons_that_are_too_large_or_no_png_are_refused() {
        let refused = |png: Vec<u8>| AppIcon::new(png).unwrap_err();
        assert_eq!(refused(png(16, 16, MAX_ICON_LEN)), DecodeError::BadValue("icon length"));
        for (width, height) in [(0, 16), (16, 0), (257, 16), (16, 257), (u32::MAX, u32::MAX)] {
            assert_eq!(refused(png(width, height, 9)), DecodeError::BadValue("icon size"));
        }
        let good = png(16, 16, 0);
        for cut in 0..good.len() {
            assert_eq!(refused(good[..cut].to_vec()), DecodeError::BadValue("icon format"), "cut to {cut}");
        }
        for at in 0..16 {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert_eq!(refused(bad), DecodeError::BadValue("icon format"), "byte {at}");
        }
    }
}
