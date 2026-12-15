//! Drawing into a bitmap of an exact size, without a window or a screen, with
//! the same colours on every Mac.

use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSGradient, NSGraphicsContext, NSImageInterpolation,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::ptr::null_mut;

/// A bitmap of `side` × `side` pixels. `draw` gets the rectangle to fill, in
/// pixels with the origin at the bottom left.
pub(super) fn bitmap(side: usize, draw: impl FnOnce(NSRect)) -> Option<Retained<NSBitmapImageRep>> {
    // SAFETY: without planes of ours AppKit allocates the pixels, 4 samples of
    // 8 bits each; the colour space's name is a constant.
    let bitmap = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), null_mut(), side as isize, side as isize, 8, 4, true, false,
            NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    context.setImageInterpolation(NSImageInterpolation::High);
    draw(square(0.0, 0.0, side as f64));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    Some(bitmap)
}

pub(super) fn square(x: f64, y: f64, side: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(side, side))
}

/// `rect` made smaller by `share` of its width on every side.
pub(super) fn inset(rect: NSRect, share: f64) -> NSRect {
    let by = rect.size.width * share;
    NSRect::new(
        NSPoint::new(rect.origin.x + by, rect.origin.y + by),
        NSSize::new(rect.size.width - 2.0 * by, rect.size.height - 2.0 * by),
    )
}

/// A colour given as 0xRRGGBB.
pub(super) fn colour(rgb: u32, alpha: f64) -> Retained<NSColor> {
    let part = |shift: u32| f64::from(rgb >> shift & 0xff) / 255.0;
    NSColor::colorWithDeviceRed_green_blue_alpha(part(16), part(8), part(0), alpha)
}

pub(super) fn gradient(from: u32, to: u32) -> Option<Retained<NSGradient>> {
    NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &colour(from, 1.0), &colour(to, 1.0))
}
