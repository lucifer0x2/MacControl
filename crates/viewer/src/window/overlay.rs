//! Text over the picture: in its place, or as a small label at its lower edge.

use super::words::Words;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSFont, NSLineBreakMode, NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{ns_string, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

/// From the label to the edges of the window, and from its text to its own.
const MARGIN: f64 = 10.0;
const PADDING: f64 = 10.0;

define_class!(
    // SAFETY: NSView allows subclassing; `Pane` has no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteWindowPane"]
    struct Pane;

    unsafe impl NSObjectProtocol for Pane {}

    impl Pane {
        /// Clicks go to the picture below.
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }
    }
);

pub(super) struct Overlay {
    curtain: Retained<Pane>,
    title: Retained<NSTextField>,
    hint: Retained<NSTextField>,
    label: Retained<Pane>,
    text: Retained<NSTextField>,
}

impl Overlay {
    /// Covers all of `parent`, whatever its size becomes.
    pub fn new(mtm: MainThreadMarker, parent: &NSView) -> Overlay {
        let all = parent.bounds();
        let curtain = pane(mtm, all, &NSColor::blackColor(), 0.0);
        curtain.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let line = |from_middle: f64, height: f64, font: &NSFont, colour: &NSColor| {
            let field = text_field(mtm, font, colour);
            let origin = NSPoint::new(MARGIN, all.size.height / 2.0 + from_middle);
            field.setFrame(NSRect::new(origin, NSSize::new((all.size.width - 2.0 * MARGIN).max(0.0), height)));
            field.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewMinYMargin
                    | NSAutoresizingMaskOptions::ViewMaxYMargin,
            );
            curtain.addSubview(&field);
            field
        };
        let grey = NSColor::colorWithWhite_alpha(0.7, 1.0);
        let title = line(8.0, 24.0, &NSFont::boldSystemFontOfSize(17.0), &NSColor::whiteColor());
        let hint = line(-38.0, 36.0, &NSFont::systemFontOfSize(13.0), &grey);
        parent.addSubview(&curtain);

        let label = pane(mtm, NSRect::ZERO, &NSColor::colorWithWhite_alpha(0.1, 0.85), 6.0);
        label.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        let text = text_field(mtm, &NSFont::systemFontOfSize(11.0), &NSColor::whiteColor());
        label.addSubview(&text);
        parent.addSubview(&label);
        Overlay { curtain, title, hint, label, text }
    }

    pub fn show(&self, words: &Words) {
        self.curtain.setHidden(!matches!(words, Words::InPlace(..)));
        self.label.setHidden(!matches!(words, Words::Below(_)));
        match words {
            Words::None => {}
            Words::InPlace(title, hint) => {
                self.title.setStringValue(&NSString::from_str(title));
                self.hint.setStringValue(&NSString::from_str(hint));
            }
            Words::Below(text) => {
                self.text.setStringValue(&NSString::from_str(text));
                self.fit_label();
            }
        }
    }

    /// What can be read now, for tests.
    pub fn text(&self) -> String {
        let fields = [(&self.curtain, &self.title), (&self.curtain, &self.hint), (&self.label, &self.text)];
        let seen = fields.iter().filter(|(pane, _)| !pane.isHidden()).map(|(_, field)| field.stringValue().to_string());
        seen.collect::<Vec<_>>().join(" ")
    }

    /// Makes the label as small as its text allows in a window of this width.
    pub fn fit_label(&self) {
        let width = self.curtain.bounds().size.width;
        let widest = NSSize::new((width - 2.0 * (MARGIN + PADDING)).max(1.0), 1000.0);
        let Some(cell) = self.text.cell() else { return };
        let size = cell.cellSizeForBounds(NSRect::new(NSPoint::ZERO, widest));
        let (text, size) = (NSSize::new(size.width.ceil(), size.height.ceil()), NSSize::new(PADDING, PADDING / 2.0));
        let whole = NSSize::new(text.width + 2.0 * size.width, text.height + 2.0 * size.height);
        self.text.setFrame(NSRect::new(NSPoint::new(size.width, size.height), text));
        self.label.setFrame(NSRect::new(NSPoint::new(((width - whole.width) / 2.0).round(), MARGIN), whole));
    }
}

fn pane(mtm: MainThreadMarker, frame: NSRect, colour: &NSColor, corner: f64) -> Retained<Pane> {
    let this = Pane::alloc(mtm).set_ivars(());
    // SAFETY: NSView's designated initialiser.
    let pane: Retained<Pane> = unsafe { msg_send![super(this), initWithFrame: frame] };
    pane.setWantsLayer(true);
    if let Some(layer) = pane.layer() {
        layer.setBackgroundColor(Some(&colour.CGColor()));
        layer.setCornerRadius(corner);
    }
    pane.setHidden(true);
    pane
}

fn text_field(mtm: MainThreadMarker, font: &NSFont, colour: &NSColor) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
    field.setSelectable(false);
    field.setFont(Some(font));
    field.setTextColor(Some(colour));
    field.setAlignment(NSTextAlignment::Center);
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    field
}
