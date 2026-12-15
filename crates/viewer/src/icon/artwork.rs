//! MacControl's own pictures, drawn in code: the app's icon, the badge on a
//! remote window's icon, and the icon of a remote app that sent none. The mark
//! is a pointer; in the app's icon it reaches out of a screen.

use super::canvas::{colour, gradient, inset, square};
use objc2::rc::Retained;
use objc2_app_kit::{NSBezierPath, NSLineJoinStyle};
use objc2_foundation::{NSPoint, NSRect, NSSize};

const WHITE: u32 = 0xffffff;
const DARK: u32 = 0x10203a;
/// The mark's background, from the top left to the bottom right.
const TEAL: u32 = 0x12a89a;
const INDIGO: u32 = 0x2b3bc4;
const DIAGONAL: f64 = -45.0;
/// Below this many pixels a screen around the pointer would only be noise.
const SMALLEST_SCREEN: f64 = 48.0;
/// The margin and corners of an app's icon on macOS.
const MARGIN: f64 = 100.0 / 1024.0;
const CORNER: f64 = 185.0 / 824.0;

/// MacControl's icon, with the margin around it that macOS expects.
pub(super) fn app(rect: NSRect) {
    let tile = inset(rect, MARGIN);
    let side = tile.size.width;
    let at = |x: f64, y: f64| NSPoint::new(tile.origin.x + x * side, tile.origin.y + y * side);
    fill_gradient(&rounded(tile, CORNER));
    if rect.size.width < SMALLEST_SCREEN {
        pointer(square(at(0.2, 0.0).x, at(0.0, 0.2).y, 0.62 * side), WHITE);
        return;
    }
    let screen = NSRect::new(at(0.17, 0.34), NSSize::new(0.60 * side, 0.46 * side));
    let outline = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(screen, 0.08 * side, 0.08 * side);
    colour(WHITE, 0.25).setFill();
    outline.fill();
    colour(WHITE, 1.0).setStroke();
    outline.setLineWidth(0.055 * side);
    outline.stroke();
    let mark = square(at(0.40, 0.0).x, at(0.0, 0.13).y, 0.46 * side);
    // The pointer keeps its distance from the screen's edge.
    let gap = pointer_path(mark);
    gap.setLineWidth(0.13 * side);
    colour(0x2358b8, 1.0).setStroke();
    gap.stroke();
    pointer(mark, WHITE);
}

/// The badge: the pointer on the mark's colours, in a white rim that sets it off
/// from dark icons and a thin dark line that sets the rim off from light ones.
pub(super) fn badge(rect: NSRect) {
    colour(DARK, 0.45).setFill();
    NSBezierPath::bezierPathWithOvalInRect(rect).fill();
    colour(WHITE, 1.0).setFill();
    NSBezierPath::bezierPathWithOvalInRect(inset(rect, 0.02)).fill();
    fill_gradient(&NSBezierPath::bezierPathWithOvalInRect(inset(rect, 0.09)));
    let side = rect.size.width;
    pointer(square(rect.origin.x + 0.27 * side, rect.origin.y + 0.25 * side, 0.48 * side), WHITE);
}

/// An app nothing is known about: a plain window.
pub(super) fn unknown_app(rect: NSRect) {
    let tile = inset(rect, MARGIN);
    let side = tile.size.width;
    let outline = rounded(tile, CORNER);
    colour(0xcbd3df, 1.0).setFill();
    outline.fill();
    let window = |height: f64| {
        NSRect::new(
            NSPoint::new(tile.origin.x + 0.18 * side, tile.origin.y + 0.24 * side),
            NSSize::new(0.64 * side, height * side),
        )
    };
    let body = window(0.52);
    colour(0x5d6880, 1.0).setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(body, 0.07 * side, 0.07 * side).fill();
    colour(WHITE, 1.0).setFill();
    let content = NSRect::new(
        NSPoint::new(body.origin.x + 0.035 * side, body.origin.y + 0.035 * side),
        NSSize::new(body.size.width - 0.07 * side, 0.36 * side),
    );
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(content, 0.035 * side, 0.035 * side).fill();
}

fn rounded(rect: NSRect, corner: f64) -> Retained<NSBezierPath> {
    let radius = corner * rect.size.width;
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius)
}

fn fill_gradient(path: &NSBezierPath) {
    if let Some(gradient) = gradient(TEAL, INDIGO) {
        gradient.drawInBezierPath_angle(path, DIAGONAL);
    }
}

fn pointer(rect: NSRect, fill: u32) {
    let path = pointer_path(rect);
    colour(fill, 1.0).set();
    path.fill();
    // Rounds the corners.
    path.setLineWidth(0.1 * rect.size.width);
    path.stroke();
}

/// An arrowhead pointing to the top left, symmetric about its direction.
fn pointer_path(rect: NSRect) -> Retained<NSBezierPath> {
    let side = rect.size.width;
    let at = |x: f64, y: f64| NSPoint::new(rect.origin.x + x * side, rect.origin.y + y * side);
    let path = NSBezierPath::new();
    path.moveToPoint(at(0.0, 1.0));
    path.lineToPoint(at(0.36, 0.0));
    path.lineToPoint(at(0.53, 0.47));
    path.lineToPoint(at(1.0, 0.64));
    path.closePath();
    path.setLineJoinStyle(NSLineJoinStyle::Round);
    path
}
