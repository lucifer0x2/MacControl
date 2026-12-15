//! The window and the layer for its picture, before either shows anything.

use super::fit::SMALLEST;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSColor, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_av_foundation::{AVLayerVideoGravityResizeAspect, AVSampleBufferDisplayLayer};
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// Until the host says how large its window is.
pub(super) const FIRST_SIZE: NSSize = NSSize { width: 960.0, height: 640.0 };

/// Keeps the picture's shape whatever that of the window is.
pub(super) fn picture_layer() -> Retained<AVSampleBufferDisplayLayer> {
    // SAFETY: plain object creation and property setters.
    unsafe {
        let layer = AVSampleBufferDisplayLayer::new();
        if let Some(gravity) = AVLayerVideoGravityResizeAspect {
            layer.setVideoGravity(gravity);
        }
        layer
    }
}

pub(super) fn empty_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let frame = NSRect::new(NSPoint::ZERO, FIRST_SIZE);
    // SAFETY: standard window initialiser; `Ui` keeps the window alive.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setBackgroundColor(Some(&NSColor::blackColor()));
    window.setContentMinSize(NSSize::new(SMALLEST.0, SMALLEST.1));
    // The green button zooms: a whole screen is what Remote Desktop is for.
    window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenNone);
    // macOS would save the title, and open the window again without its host.
    window.setRestorable(false);
    window
}
