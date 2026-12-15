//! Pictures that say what they are: where they come from and which one it is
//! can be read off them again, also after an encoder and a decoder and in
//! another size.

use crate::cf::{self, Dict};
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_32BGRA, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRow, CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferIsPlanar, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
};
use std::ptr::{null_mut, NonNull};

/// What a picture says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// `DISPLAY` or the number of a window.
    pub source: u16,
    /// Which capture of that source drew it, from 1.
    pub run: u8,
    /// Counts the pictures of the source over all captures, from 1. Goes up to
    /// 2^24 and starts over.
    pub count: u32,
}

/// The mark takes up the upper half of a picture: a check byte behind its 48
/// bits, as black and white fields, eight in a row.
const COLUMNS: usize = 8;
const ROWS: usize = 7;
const DARK: u8 = 40;
const LIGHT: u8 = 210;

impl Mark {
    pub fn to_bytes(self) -> [u8; ROWS] {
        let [source_high, source_low] = self.source.to_be_bytes();
        let [_, count_high, count_middle, count_low] = self.count.to_be_bytes();
        let mut bytes = [source_high, source_low, self.run, count_high, count_middle, count_low, 0];
        bytes[ROWS - 1] = check(&bytes[..ROWS - 1]);
        bytes
    }

    /// `None` if this is no mark.
    pub fn from_bytes(bytes: [u8; ROWS]) -> Option<Mark> {
        let [source_high, source_low, run, count_high, count_middle, count_low, sum] = bytes;
        (sum == check(&bytes[..ROWS - 1])).then(|| Mark {
            source: u16::from_be_bytes([source_high, source_low]),
            run,
            count: u32::from_be_bytes([0, count_high, count_middle, count_low]),
        })
    }
}

fn check(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0xA5, |sum: u8, byte| sum.rotate_left(3) ^ byte)
}

/// A picture with this mark, over stripes that move from one to the next.
pub fn draw(size: (u32, u32), bgra: bool, mark: Mark) -> CFRetained<CVPixelBuffer> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let bits = mark.to_bytes();
    let (field_width, field_height) = fields(width, height);
    // Every row is one of few, so that large pictures are drawn fast.
    let marked: Vec<Vec<u8>> = bits
        .iter()
        .map(|byte| {
            let light = |x: usize| byte >> (COLUMNS - 1 - (x / field_width).min(COLUMNS - 1)) & 1 == 1;
            (0..width).map(|x| if light(x) { LIGHT } else { DARK }).collect()
        })
        .collect();
    let stripes: Vec<Vec<u8>> = (0..16)
        .map(|row| (0..width).map(|x| 16 + ((x / 4 + row * 11 + mark.count as usize * 3) % 200) as u8).collect())
        .collect();
    paint(size, bgra, |y| match y / field_height {
        row if row < ROWS && y < height / 2 => &marked[row],
        _ => &stripes[y / 8 % stripes.len()],
    })
}

/// A dark picture without a mark.
pub fn plain(width: u32, height: u32) -> CFRetained<CVPixelBuffer> {
    let row = vec![DARK; width as usize];
    paint((width, height), false, |_| &row)
}

/// Noise, another one for every `seed`: the hardest there is to encode.
pub fn noise(width: u32, height: u32, seed: u32) -> CFRetained<CVPixelBuffer> {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    let rows: Vec<Vec<u8>> = (0..height)
        .map(|_| {
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 24) as u8
            };
            (0..width).map(|_| next()).collect()
        })
        .collect();
    paint((width, height), false, |y| &rows[y])
}

/// Width and height of one field.
fn fields(width: usize, height: usize) -> (usize, usize) {
    ((width / COLUMNS).max(1), (height / 2 / ROWS).max(1))
}

/// Reads the mark off a picture in 4:2:0 or BGRA.
pub fn read(image: &CVPixelBuffer) -> Option<Mark> {
    let (width, height) = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image));
    // SAFETY: read inside the lock and within the sizes the buffer reports.
    unsafe {
        CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
        let planar = CVPixelBufferIsPlanar(image);
        let (base, stride, step) = if planar {
            (CVPixelBufferGetBaseAddressOfPlane(image, 0), CVPixelBufferGetBytesPerRowOfPlane(image, 0), 1)
        } else {
            (CVPixelBufferGetBaseAddress(image), CVPixelBufferGetBytesPerRow(image), 4)
        };
        let known = planar || CVPixelBufferGetPixelFormatType(image) == kCVPixelFormatType_32BGRA;
        let at = |x: usize, y: usize| *(base as *const u8).add(y * stride + x * step);
        let mark = (known && !base.is_null()).then(|| read_brightness(width, height, at)).flatten();
        CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
        mark
    }
}

/// Reads the mark off whatever says how bright a pixel is.
pub fn read_brightness(width: usize, height: usize, at: impl Fn(usize, usize) -> u8) -> Option<Mark> {
    let (field_width, field_height) = fields(width, height);
    if width < COLUMNS * 3 || height < ROWS * 6 {
        return None;
    }
    let mut bytes = [0u8; ROWS];
    for (row, byte) in bytes.iter_mut().enumerate() {
        for column in 0..COLUMNS {
            let (x, y) = (column * field_width + field_width / 2, row * field_height + field_height / 2);
            let around = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| u32::from(at(x + dx, y + dy)));
            let light = around.iter().sum::<u32>() / 4 > u32::from(DARK / 2 + LIGHT / 2);
            *byte = *byte << 1 | u8::from(light);
        }
    }
    Mark::from_bytes(bytes)
}

/// Fills a new picture row by row with brightness.
fn paint<'a>((width, height): (u32, u32), bgra: bool, row: impl Fn(usize) -> &'a Vec<u8>) -> CFRetained<CVPixelBuffer> {
    let (width, height) = (width as usize, height as usize);
    let format = if bgra { kCVPixelFormatType_32BGRA } else { kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange };
    let attributes = Dict::empty();
    let surface: CFRetained<Dict> = Dict::empty();
    let mut out: *mut CVPixelBuffer = null_mut();
    // SAFETY: valid attributes; `out` receives a +1 reference on success; the
    // planes are written inside the lock and within their reported sizes.
    unsafe {
        attributes.set(kCVPixelBufferIOSurfacePropertiesKey, surface.as_ref());
        let options = Some(cf::untyped(&attributes));
        let status = CVPixelBufferCreate(None, width, height, format, options, NonNull::from(&mut out));
        assert_eq!(status, 0, "CVPixelBufferCreate {width}x{height}");
        let buffer = CFRetained::from_raw(NonNull::new(out).expect("a pixel buffer"));
        CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        if bgra {
            let base = CVPixelBufferGetBaseAddress(&buffer) as *mut u8;
            let stride = CVPixelBufferGetBytesPerRow(&buffer);
            for y in 0..height {
                let pixels = std::slice::from_raw_parts_mut(base.add(y * stride), width * 4);
                for (pixel, value) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(row(y)) {
                    *pixel = [*value, *value, *value, 255];
                }
            }
        } else {
            let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, 0) as *mut u8;
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0);
            for y in 0..height {
                std::ptr::copy_nonoverlapping(row(y).as_ptr(), base.add(y * stride), width);
            }
            let base = CVPixelBufferGetBaseAddressOfPlane(&buffer, 1) as *mut u8;
            let stride = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 1);
            std::ptr::write_bytes(base, 128, stride * height.div_ceil(2));
        }
        CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
        buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_reads_back_in_any_size_and_format() {
        for mark in [
            Mark { source: 0, run: 1, count: 1 },
            Mark { source: 41_000, run: 255, count: 0xAB_CDEF },
            Mark { source: u16::MAX, run: 7, count: 0xFF_FFFF },
        ] {
            for (size, bgra) in [((64, 64), false), ((640, 400), false), ((640, 400), true), ((1302, 734), false)] {
                assert_eq!(read(&draw(size, bgra, mark)), Some(mark), "{size:?} {bgra}");
            }
        }
    }

    #[test]
    fn a_picture_without_a_mark_has_none() {
        assert_eq!(read(&plain(640, 400)), None);
        assert_eq!(read(&plain(4, 4)), None);
    }

    #[test]
    fn a_mark_that_was_damaged_is_none() {
        let good = Mark { source: 3, run: 2, count: 77 }.to_bytes();
        for at in 0..ROWS {
            let mut bad = good;
            bad[at] ^= 0x10;
            assert_eq!(Mark::from_bytes(bad), None, "byte {at}");
        }
    }
}
