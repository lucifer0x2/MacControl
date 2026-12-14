//! The quality ladder: which picture sizes and frame rates exist, and which
//! of them a viewer setting allows.

use macremote_proto::MaxRes;

/// One step of the quality ladder. `height` is the largest frame height
/// (`None` for the display's own) and `min_bitrate` the lowest rate it is used at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rung {
    pub height: Option<u32>,
    pub fps: u32,
    pub min_bitrate: u32,
}

/// Highest quality first.
pub const LADDER: [Rung; 6] = [
    Rung { height: None, fps: 60, min_bitrate: 12_000_000 },
    Rung { height: Some(1440), fps: 60, min_bitrate: 8_000_000 },
    Rung { height: Some(1080), fps: 60, min_bitrate: 5_000_000 },
    Rung { height: Some(1080), fps: 30, min_bitrate: 3_000_000 },
    Rung { height: Some(720), fps: 30, min_bitrate: 1_500_000 },
    Rung { height: Some(720), fps: 15, min_bitrate: 0 },
];

/// Frame size for a height limit: the display's aspect ratio, even dimensions,
/// never larger than the display. 3024x1964 limited to 1080 gives 1664x1080.
pub fn scaled_size(native: (u32, u32), max_height: Option<u32>) -> (u32, u32) {
    let even_up = |v: u32| (v + 1) & !1;
    let (w, h) = native;
    match max_height {
        Some(cap) if cap < h => {
            let scaled = (w as u64 * cap as u64).div_ceil(h as u64) as u32;
            (even_up(scaled), even_up(cap))
        }
        _ => (even_up(w), even_up(h)),
    }
}

/// The best rung a viewer setting allows. `Auto` picks the smallest ladder
/// height that still fills the viewer's video area (`view_height` pixels;
/// 0 means unknown and allows the native size).
pub fn ceiling_rung(native_height: u32, cap: MaxRes, view_height: u32) -> usize {
    let limit = match cap {
        MaxRes::Native => None,
        MaxRes::Auto => {
            [720, 1080, 1440].into_iter().find(|&h| view_height != 0 && view_height <= h && h < native_height)
        }
        fixed => fixed.height_cap(),
    };
    let Some(limit) = limit else { return 0 };
    LADDER.iter().position(|r| r.height.is_some_and(|h| h <= limit)).unwrap_or(LADDER.len() - 1)
}
