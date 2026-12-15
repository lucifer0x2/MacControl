//! Parts that the main window's faces are made of.

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions, NSColor, NSFont,
    NSTextField, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

pub(super) fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// A view to fill the window with. The window is black, so the dark look keeps
/// the text readable.
pub(super) fn dark_view(mtm: MainThreadMarker, size: NSSize) -> Retained<NSView> {
    let view = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, size.width, size.height));
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    // SAFETY: reading a constant.
    if let Some(dark) = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }) {
        view.setAppearance(Some(&dark));
    }
    view
}

/// A view for the window, and in it a panel of fixed size that stays in the
/// middle.
pub(super) fn centred(mtm: MainThreadMarker, size: NSSize) -> (Retained<NSView>, Retained<NSView>) {
    let view = dark_view(mtm, size);
    let panel = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, size.width, size.height));
    panel.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMinXMargin
            | NSAutoresizingMaskOptions::ViewMaxXMargin
            | NSAutoresizingMaskOptions::ViewMinYMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    view.addSubview(&panel);
    (view, panel)
}

/// Text of several lines in the small size, in the second colour.
pub(super) fn small_text(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(NSFont::smallSystemFontSize())));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label
}

pub(super) fn heading(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
    label
}
