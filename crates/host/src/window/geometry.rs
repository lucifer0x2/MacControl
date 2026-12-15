//! Points, sizes and rectangles as the window server has them: in points, over
//! all displays, with the origin at the main display's top left.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Sizes closer than this are the same: a window may stand on half points.
const SAME_SIZE: f64 = 1.0;

impl Size {
    pub fn is_about(self, other: Size) -> bool {
        (self.width - other.width).abs() < SAME_SIZE && (self.height - other.height).abs() < SAME_SIZE
    }
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect { x, y, width, height }
    }

    pub fn size(self) -> Size {
        Size { width: self.width, height: self.height }
    }

    pub fn is_empty(self) -> bool {
        !(self.width > 0.0 && self.height > 0.0)
    }

    pub fn contains(self, at: Point) -> bool {
        at.x >= self.x && at.y >= self.y && at.x < self.x + self.width && at.y < self.y + self.height
    }

    /// The area that both cover.
    pub fn shared(self, other: Rect) -> f64 {
        let width = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let height = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        width.max(0.0) * height.max(0.0)
    }

    /// Same place and size, but for rounding.
    pub fn is_about(self, other: Rect) -> bool {
        (self.x - other.x).abs() < SAME_SIZE
            && (self.y - other.y).abs() < SAME_SIZE
            && self.size().is_about(other.size())
    }

    /// `size`, cut to what fits between this rectangle's corner and the far
    /// edges of `display`, but never to less than it has already.
    pub fn room_for(self, size: Size, display: Rect) -> Size {
        let fits = |wanted: f64, has: f64, left: f64| wanted.min(left.max(has));
        Size {
            width: fits(size.width, self.width, display.x + display.width - self.x),
            height: fits(size.height, self.height, display.y + display.height - self.y),
        }
    }

    /// The point at 0..1 across and down, always inside. `None` for a position
    /// that is no number, or a rectangle without any points.
    pub fn at(self, x: f32, y: f32) -> Option<Point> {
        if self.is_empty() || !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some(Point {
            x: self.x + f64::from(x.clamp(0.0, 1.0)) * (self.width - 1.0).max(0.0),
            y: self.y + f64::from(y.clamp(0.0, 1.0)) * (self.height - 1.0).max(0.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_is_mapped_into_the_window_wherever_it_stands() {
        // On a display left of the main one.
        let window = Rect::new(-800.0, 100.0, 401.0, 201.0);
        assert_eq!(window.at(0.0, 0.0), Some(Point { x: -800.0, y: 100.0 }));
        assert_eq!(window.at(0.5, 0.5), Some(Point { x: -600.0, y: 200.0 }));
        let corner = window.at(1.0, 1.0).unwrap();
        assert!(window.contains(corner), "the far edge is still the window: {corner:?}");
    }

    #[test]
    fn what_is_outside_is_brought_to_the_edge_and_nonsense_is_no_point() {
        let window = Rect::new(10.0, 10.0, 100.0, 100.0);
        assert_eq!(window.at(-3.0, 7.0), window.at(0.0, 1.0));
        for (x, y) in [(f32::NAN, 0.5), (0.5, f32::INFINITY), (f32::NEG_INFINITY, 0.5)] {
            assert_eq!(window.at(x, y), None);
        }
        for empty in [Rect::new(10.0, 10.0, 0.0, 5.0), Rect::new(10.0, 10.0, 5.0, f64::NAN)] {
            assert_eq!(empty.at(0.5, 0.5), None);
        }
    }

    #[test]
    fn a_window_grows_only_as_far_as_the_display_goes() {
        let display = Rect::new(0.0, 0.0, 1500.0, 900.0);
        let window = Rect::new(1000.0, 100.0, 300.0, 200.0);
        let size = |width, height| Size { width, height };
        assert_eq!(window.room_for(size(400.0, 500.0), display), size(400.0, 500.0));
        assert_eq!(window.room_for(size(4000.0, 4000.0), display), size(500.0, 800.0));
        assert_eq!(window.room_for(size(100.0, 100.0), display), size(100.0, 100.0), "smaller is always fine");
        let half_off = Rect::new(1400.0, 100.0, 300.0, 200.0);
        assert_eq!(half_off.room_for(size(600.0, 300.0), display), size(300.0, 300.0), "it keeps what it has");
    }

    #[test]
    fn rectangles_share_what_both_cover() {
        let one = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(one.shared(Rect::new(5.0, 5.0, 10.0, 10.0)), 25.0);
        assert_eq!(one.shared(Rect::new(10.0, 0.0, 10.0, 10.0)), 0.0);
        assert_eq!(one.shared(Rect::new(-5.0, 20.0, 50.0, 10.0)), 0.0);
        assert!(one.is_about(Rect::new(0.5, 0.0, 10.5, 10.0)));
        assert!(!one.is_about(Rect::new(0.0, 0.0, 11.0, 10.0)));
    }
}
