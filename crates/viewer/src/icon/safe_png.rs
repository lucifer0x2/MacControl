//! What a host sends as an app's icon, checked before a decoder sees it.

use macremote_proto::{MAX_ICON_LEN, MAX_ICON_SIDE};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The chunks that make up the picture. Others are left out, as some of them
/// unpack to any size: text, colour profiles, animations.
const PICTURE: [&[u8; 4]; 5] = [b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND"];
const HEADER_BYTES: usize = 13;
/// A chunk's length and name before its data, and the checksum after it.
const BEFORE: usize = 8;
const AFTER: usize = 4;

/// The picture in `bytes` and nothing else, or `None` if that is not a whole PNG
/// within the limits. Its colours are taken to be sRGB.
pub(super) fn picture_only(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > MAX_ICON_LEN {
        return None;
    }
    let mut rest = bytes.strip_prefix(SIGNATURE)?;
    let mut picture = SIGNATURE.to_vec();
    let mut first = true;
    loop {
        let length = u32::from_be_bytes(rest.first_chunk().copied()?) as usize;
        let (chunk, after) = rest.split_at_checked(length.checked_add(BEFORE + AFTER)?)?;
        let name = &chunk[4..BEFORE];
        if first != (name == b"IHDR") || (first && !header_is_fine(&chunk[BEFORE..BEFORE + length])) {
            return None;
        }
        first = false;
        if PICTURE.iter().any(|known| known.as_slice() == name) {
            picture.extend_from_slice(chunk);
        }
        if name == b"IEND" {
            return Some(picture);
        }
        rest = after;
    }
}

fn header_is_fine(header: &[u8]) -> bool {
    let side = |at: usize| header.get(at..at + 4).and_then(|bytes| bytes.try_into().ok()).map(u32::from_be_bytes);
    let allowed = |side: Option<u32>| side.is_some_and(|side| (1..=MAX_ICON_SIDE).contains(&side));
    header.len() == HEADER_BYTES && allowed(side(0)) && allowed(side(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        // The checksum is the decoder's business.
        [&(data.len() as u32).to_be_bytes(), name.as_slice(), data, &[0; 4]].concat()
    }

    fn header(width: u32, height: u32) -> Vec<u8> {
        let data = [width.to_be_bytes().as_slice(), &height.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        chunk(b"IHDR", &data)
    }

    fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
        [SIGNATURE, &chunks.concat()].concat()
    }

    #[test]
    fn only_the_picture_gets_through() {
        let (header, data, end) = (header(256, 1), chunk(b"IDAT", b"pixels"), chunk(b"IEND", b""));
        let plain = png(&[header.clone(), data.clone(), end.clone()]);
        assert_eq!(picture_only(&plain), Some(plain.clone()));
        let more = [header, chunk(b"zTXt", b"a bomb"), chunk(b"iCCP", b"another"), data, end, b"trailer".to_vec()];
        assert_eq!(picture_only(&png(&more)), Some(plain));
    }

    #[test]
    fn a_picture_larger_than_allowed_is_not_decoded() {
        for (width, height) in [(257, 256), (256, 257), (0, 16), (16, 0), (u32::MAX, u32::MAX)] {
            let file = png(&[header(width, height), chunk(b"IEND", b"")]);
            assert_eq!(picture_only(&file), None, "{width}x{height}");
        }
        let heavy = png(&[header(16, 16), chunk(b"IDAT", &vec![0; MAX_ICON_LEN]), chunk(b"IEND", b"")]);
        assert_eq!(picture_only(&heavy), None);
    }

    #[test]
    fn what_is_not_a_whole_png_is_refused() {
        let whole = png(&[header(16, 16), chunk(b"IDAT", b"pixels"), chunk(b"IEND", b"")]);
        assert!(picture_only(&whole).is_some());
        for length in 0..whole.len() {
            assert_eq!(picture_only(&whole[..length]), None, "cut to {length} bytes");
        }
        assert_eq!(picture_only(b"GIF89a"), None);
        let headless = png(&[chunk(b"IDAT", b"pixels"), header(16, 16), chunk(b"IEND", b"")]);
        assert_eq!(picture_only(&headless), None);
        let twice = png(&[header(16, 16), header(16, 16), chunk(b"IEND", b"")]);
        assert_eq!(picture_only(&twice), None);
        let mut overlong = whole;
        overlong[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(picture_only(&overlong), None);
    }
}
