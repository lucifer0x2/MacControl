//! Whether a picture shows a window in the size that is expected.

use super::Points;

/// What ScreenCaptureKit says about the window in a picture. `size` is, in the
/// words of SCStream.h, the "size of content in points in surface", `scale` the
/// "scaling factor from original content size to its size in surface", and
/// `pixels_per_point` that of the display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Content {
    pub size: Points,
    pub scale: f64,
    pub pixels_per_point: f64,
}

/// Off by less than this many points, or by this share, is rounding: pictures
/// have even sides.
const ROUNDING: f64 = 1.5;
const ROUNDING_SHARE: f64 = 0.005;

impl Content {
    /// A window that fills its picture at full resolution.
    pub fn whole(size: Points, pixels_per_point: f64) -> Content {
        Content { size, scale: 1.0, pixels_per_point }
    }

    /// Whether the window had this size when the picture was taken. While it
    /// changes, pictures come that show the new size squeezed into the old one.
    ///
    /// The header leaves open whether the size or the scale may count pixels
    /// where it says points, so a window that is off by just that factor, in
    /// both directions alike, is taken for the expected one. Nothing is said
    /// about numbers that are none: then the window server's word has to do.
    pub fn shows(&self, points: Points) -> bool {
        let (width, height) = (self.size.width / self.scale, self.size.height / self.scale);
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return true;
        }
        let is = |seen: f64, expected: f64| (seen - expected).abs() <= ROUNDING.max(expected * ROUNDING_SHARE);
        let density = if self.pixels_per_point.is_finite() { self.pixels_per_point.max(1.0) } else { 1.0 };
        [1.0, density, 1.0 / density].iter().any(|by| is(width / by, points.width) && is(height / by, points.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Points = Points { width: 1200.0, height: 800.0 };

    fn content(width: f64, height: f64, scale: f64) -> Content {
        Content { size: Points { width, height }, scale, pixels_per_point: 2.0 }
    }

    #[test]
    fn a_window_is_recognised_at_any_scale() {
        assert!(Content::whole(WINDOW, 2.0).shows(WINDOW));
        assert!(content(600.0, 400.0, 0.5).shows(WINDOW), "in a picture of half the size");
        assert!(content(810.6, 540.2, 0.6755).shows(WINDOW), "with rounding");
    }

    #[test]
    fn a_window_of_another_size_is_not_the_expected_one() {
        // Already larger, and squeezed into the old picture.
        assert!(!content(1200.0, 757.9, 0.9231).shows(WINDOW));
        assert!(!content(1066.7, 800.0, 1.0).shows(WINDOW));
        // Same shape, another size.
        assert!(!content(1200.0, 800.0, 0.8).shows(WINDOW));
        assert!(!content(1180.0, 800.0, 1.0).shows(WINDOW));
    }

    #[test]
    fn numbers_in_pixels_do_not_hide_the_window() {
        assert!(content(2400.0, 1600.0, 1.0).shows(WINDOW));
        assert!(content(1200.0, 800.0, 2.0).shows(WINDOW));
        assert!(!content(2400.0, 800.0, 1.0).shows(WINDOW), "only in one direction");
    }

    #[test]
    fn numbers_that_are_none_decide_nothing() {
        for (width, height, scale) in [(0.0, 0.0, 1.0), (1200.0, 800.0, 0.0), (f64::NAN, 800.0, 1.0), (9.0, 9.0, -1.0)]
        {
            assert!(content(width, height, scale).shows(WINDOW), "{width} {height} {scale}");
        }
        assert!(Content { pixels_per_point: f64::NAN, ..content(1200.0, 800.0, 1.0) }.shows(WINDOW));
    }
}
