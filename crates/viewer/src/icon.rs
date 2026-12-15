//! Icons: MacControl's own, and for the Dock those of remote apps, marked with
//! the MacControl badge in the bottom-right corner. The badge tells a remote
//! window from the same app on this Mac.

mod artwork;
mod canvas;
mod safe_png;

use canvas::{bitmap, square};
use macremote_proto::MAX_ICON_SIDE;
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSData, NSDictionary, NSPoint, NSRect, NSSize};

/// The badge's width as a share of the icon's.
const BADGE: f64 = 1.0 / 3.0;
/// The size an icon has in the Dock when it is largest, and the bitmaps it
/// comes in, so that the badge is drawn for each instead of scaled.
const POINTS: f64 = 128.0;
const PIXELS: [usize; 5] = [32, 64, 128, 256, 512];

/// The icon of the remote app whose icon its host sent as `png`, with the badge.
/// A plain window stands for the app if there is no icon or it is no good.
pub fn of_remote_app(png: Option<&[u8]>) -> Retained<NSImage> {
    let base = png.and_then(decoded);
    let icon = NSImage::initWithSize(NSImage::alloc(), NSSize::new(POINTS, POINTS));
    for rep in PIXELS.iter().filter_map(|side| marked(base.as_deref(), *side)) {
        rep.setSize(NSSize::new(POINTS, POINTS));
        icon.addRepresentation(&rep);
    }
    icon
}

/// MacControl's own icon as a PNG of `side` × `side` pixels.
pub fn of_maccontrol(side: usize) -> Option<Vec<u8>> {
    png(&*bitmap(side, artwork::app)?)
}

fn marked(base: Option<&NSBitmapImageRep>, side: usize) -> Option<Retained<NSBitmapImageRep>> {
    bitmap(side, |all| {
        let drawn = base.is_some_and(|base| base.drawInRect(all));
        if !drawn {
            artwork::unknown_app(all);
        }
        let badge = all.size.width * BADGE;
        artwork::badge(square(all.size.width - badge, 0.0, badge));
    })
}

/// The largest rectangle of the picture's shape in the middle of `all`.
fn fitted(width: f64, height: f64, all: NSRect) -> NSRect {
    let scale = all.size.width / width.max(height);
    let size = NSSize::new(width * scale, height * scale);
    NSRect::new(NSPoint::new((all.size.width - size.width) / 2.0, (all.size.height - size.height) / 2.0), size)
}

/// The host's icon as a square of `MAX_ICON_SIDE` pixels, `None` if it is no good. The
/// decoder makes an empty picture of damaged data, which counts as none.
fn decoded(png: &[u8]) -> Option<Retained<NSBitmapImageRep>> {
    let picture = NSData::with_bytes(&safe_png::picture_only(png)?);
    let picture = NSBitmapImageRep::imageRepWithData(&picture)?;
    let (width, height) = (picture.pixelsWide() as f64, picture.pixelsHigh() as f64);
    let mut drawn = false;
    let icon = bitmap(MAX_ICON_SIDE as usize, |all| drawn = picture.drawInRect(fitted(width, height, all)))?;
    (drawn && shows_something(&icon)).then_some(icon)
}

fn shows_something(icon: &NSBitmapImageRep) -> bool {
    let bytes = icon.bytesPerRow() as usize * icon.pixelsHigh() as usize;
    let data = icon.bitmapData();
    // SAFETY: the bitmap is one of `canvas::bitmap`, with rows of 4 samples of a
    // byte each, alpha last, and nobody draws into it now.
    !data.is_null()
        && unsafe { std::slice::from_raw_parts(data, bytes) }.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0)
}

fn png(rep: &NSBitmapImageRep) -> Option<Vec<u8>> {
    // SAFETY: no properties are passed, so none has a wrong type.
    let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
    data.map(|data| data.to_vec())
}

#[cfg(test)]
mod tests;
