//! The icon of an app, as a PNG that is small enough to send.

use objc2::rc::{autoreleasepool, Retained};
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation, NSDeviceRGBColorSpace, NSGraphicsContext, NSImage,
    NSRunningApplication,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize};

/// At most this many pixels wide and high, and this many bytes.
pub const LARGEST_SIDE: u32 = 256;
pub const MOST_BYTES: usize = 128 * 1024;

/// Tried from the largest on; the last one always fits.
const SIDES: [u32; 6] = [LARGEST_SIDE, 192, 128, 96, 64, 32];

/// The icon of the app that runs as `pid`, as a square PNG.
pub fn of_app(pid: i32) -> Option<Vec<u8>> {
    // The images in between are large, and this thread may have no pool.
    autoreleasepool(|_| {
        let image = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?.icon()?;
        first_that_fits(|side| png(&image, side))
    })
}

fn first_that_fits(draw: impl Fn(u32) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    SIDES.into_iter().filter_map(draw).find(|png| !png.is_empty() && png.len() <= MOST_BYTES)
}

fn png(image: &NSImage, side: u32) -> Option<Vec<u8>> {
    let pixels = side as isize;
    // SAFETY: no planes are passed in, so the new image has memory of its own.
    let bitmap: Retained<NSBitmapImageRep> = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), pixels, pixels, 8, 4, true, false, NSDeviceRGBColorSpace, 0, 0,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;
    let whole = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(f64::from(side), f64::from(side)));
    // The current context is this thread's own.
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    image.drawInRect_fromRect_operation_fraction(whole, NSRect::ZERO, NSCompositingOperation::Copy, 1.0);
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    // SAFETY: an empty dictionary of properties is valid for every type.
    let data = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::NSImageRep;

    /// Width and height as the PNG's first chunk has them.
    fn size(png: &[u8]) -> (u32, u32) {
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let number = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        (number(16), number(20))
    }

    /// An image of 512 x 512 pixels: noise, which no PNG makes smaller, or flat.
    fn image(noise: bool) -> Retained<NSImage> {
        let side = 512;
        let bitmap = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(), std::ptr::null_mut(), side, side, 8, 4, true, false, NSDeviceRGBColorSpace, side * 4, 32,
            )
        }
        .unwrap();
        let mut state = 1u32;
        let bytes: Vec<u8> = (0..side * side * 4)
            .map(|index| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if noise && index % 4 != 3 {
                    (state >> 24) as u8
                } else {
                    255
                }
            })
            .collect();
        // SAFETY: the image has as many bytes as were asked for above.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), bitmap.bitmapData(), bytes.len()) };
        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(side as f64, side as f64));
        let representation: &NSImageRep = &bitmap;
        image.addRepresentation(representation);
        image
    }

    #[test]
    fn a_plain_icon_is_sent_in_full_size() {
        let png = first_that_fits(|side| png(&image(false), side)).unwrap();
        assert_eq!(size(&png), (256, 256));
        assert!(png.len() < 10_000);
    }

    #[test]
    fn an_icon_with_too_many_bytes_gets_smaller_until_it_fits() {
        let image = image(true);
        assert!(png(&image, 256).unwrap().len() > MOST_BYTES);
        let png = first_that_fits(|side| png(&image, side)).unwrap();
        assert!(png.len() <= MOST_BYTES);
        let (width, height) = size(&png);
        assert!(width == height && (64..256).contains(&width), "{width} x {height}");
    }

    #[test]
    fn nothing_is_sent_when_no_size_fits() {
        assert_eq!(first_that_fits(|_| Some(vec![0; MOST_BYTES + 1])), None);
        assert_eq!(first_that_fits(|_| None), None);
        assert_eq!(first_that_fits(|_| Some(vec![])), None);
        assert_eq!(first_that_fits(|side| Some(vec![0; side as usize * 1024])).map(|png| png.len()), Some(128 * 1024));
    }

    #[test]
    fn no_app_has_no_icon() {
        assert_eq!(of_app(-1), None);
    }
}
