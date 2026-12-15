//! The window the picker is in while the main one shows Desktop.

use super::chrome::NAME;
use super::picker::{Picker, PICKER_SIZE};
use super::ui::fill;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSPanel, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSString};

pub(super) struct PickerPanel(Retained<NSPanel>);

impl PickerPanel {
    pub fn new(mtm: MainThreadMarker) -> PickerPanel {
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), PICKER_SIZE),
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: this struct keeps the panel alive.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(&NSString::from_str(&format!("Open Remote Window — {NAME}")));
        panel.setContentMinSize(PICKER_SIZE);
        // Its owner may be looking up something in another app.
        panel.setHidesOnDeactivate(false);
        PickerPanel(panel)
    }

    /// The user asked for it, so typing goes there.
    pub fn open(&self, picker: &Picker) {
        self.show(picker);
        self.0.makeKeyAndOrderFront(None);
        self.0.makeFirstResponder(Some(picker.first_responder()));
    }

    /// It comes by itself, and the keyboard stays where it is.
    pub fn show(&self, picker: &Picker) {
        if !self.0.isVisible() {
            self.0.center();
        }
        if let Some(content) = self.0.contentView() {
            fill(&content, picker.view());
        }
        // Hears when the user closes it, which says that they have read it.
        self.0.setDelegate(Some(ProtocolObject::from_ref(picker)));
        self.0.orderFront(None);
    }

    pub fn window(&self) -> &NSWindow {
        &self.0
    }

    pub fn is_open(&self) -> bool {
        self.0.isVisible()
    }

    pub fn close(&self) {
        self.0.orderOut(None);
    }
}
