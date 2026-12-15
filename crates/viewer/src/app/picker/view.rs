//! The picker's controls and where they are.

use super::super::panel::{rect, small_text};
use super::model::Remark;
use super::Picker;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions, NSBorderType, NSButton, NSColor, NSLineBreakMode, NSScrollView,
    NSSearchField, NSTableColumn, NSTableView, NSTableViewColumnAutoresizingStyle, NSTextAlignment, NSTextField,
    NSView,
};
use objc2_foundation::{ns_string, NSSize, NSString};

/// The picker's size before its window gives it another.
pub(in crate::app) const SIZE: NSSize = NSSize { width: 560.0, height: 380.0 };
/// What the columns are called in code.
pub(super) const APP: &str = "app";
const TITLE: &str = "title";
const APP_WIDTH: f64 = 170.0;

const MARGIN: f64 = 16.0;
const BUTTON: NSSize = NSSize { width: 100.0, height: 32.0 };
const NOTE_HEIGHT: f64 = 44.0;
/// Two lines of it.
const REMARK_HEIGHT: f64 = 32.0;
const NOTE: &str = "Clicks and resizing act on the real window on the other Mac, and can bring it to the front there. \
                    The clipboard is that of the whole Mac.";

pub(super) struct Parts {
    pub view: Retained<NSView>,
    pub search: Retained<NSSearchField>,
    pub table: Retained<NSTableView>,
    placeholder: Retained<NSTextField>,
    remark: Retained<NSTextField>,
    open: Retained<NSButton>,
}

impl Parts {
    pub fn new(mtm: MainThreadMarker, picker: &Picker) -> Parts {
        let wide = NSAutoresizingMaskOptions::ViewWidthSizable;
        let at_top = NSAutoresizingMaskOptions::ViewMinYMargin;
        let at_right = NSAutoresizingMaskOptions::ViewMinXMargin;
        let tall = NSAutoresizingMaskOptions::ViewHeightSizable;
        let view = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, SIZE.width, SIZE.height));
        view.setAutoresizingMask(wide | tall);
        let inner = SIZE.width - 2.0 * MARGIN;

        // SAFETY: the picker implements every action given here and keeps the buttons.
        let button = |title, action: Sel| unsafe {
            NSButton::buttonWithTitle_target_action(title, Some(picker), Some(action), mtm)
        };
        let row = SIZE.height - 8.0 - BUTTON.height;
        let refresh = button(ns_string!("Refresh"), sel!(refreshWindows:));
        refresh.setFrame(rect(SIZE.width - MARGIN - BUTTON.width, row, BUTTON.width, BUTTON.height));
        refresh.setAutoresizingMask(at_top | at_right);
        view.addSubview(&refresh);
        let search = NSSearchField::initWithFrame(
            NSSearchField::alloc(mtm),
            rect(MARGIN, row + 3.0, inner - BUTTON.width - 8.0, 26.0),
        );
        search.setPlaceholderString(Some(ns_string!("Search by app or title")));
        search.setAutoresizingMask(at_top | wide);
        view.addSubview(&search);

        let bottom = 8.0 + NOTE_HEIGHT + REMARK_HEIGHT + 4.0;
        let list = rect(MARGIN, bottom, inner, row - 8.0 - bottom);
        let table = table(mtm, inner);
        // SAFETY: the picker implements the selector and keeps the table.
        unsafe {
            table.setTarget(Some(picker));
            table.setDoubleAction(Some(sel!(rowDoubleClicked:)));
        }
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), list);
        scroll.setHasVerticalScroller(true);
        scroll.setBorderType(NSBorderType::LineBorder);
        scroll.setDocumentView(Some(&table));
        scroll.setAutoresizingMask(wide | tall);
        view.addSubview(&scroll);

        // Over the middle of the empty table.
        let placeholder = NSTextField::wrappingLabelWithString(ns_string!(""), mtm);
        placeholder.setAlignment(NSTextAlignment::Center);
        placeholder.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let middle = list.origin.y + list.size.height / 2.0 - 40.0;
        placeholder.setFrame(rect(MARGIN + 40.0, middle, inner - 80.0, 60.0));
        placeholder.setAutoresizingMask(wide | at_top | NSAutoresizingMaskOptions::ViewMaxYMargin);
        view.addSubview(&placeholder);

        let remark = small_text(mtm, "");
        remark.setFrame(rect(MARGIN, 8.0 + NOTE_HEIGHT, inner, REMARK_HEIGHT));
        remark.setAutoresizingMask(wide);
        view.addSubview(&remark);
        let note = small_text(mtm, NOTE);
        note.setFrame(rect(MARGIN, 6.0, inner - BUTTON.width - 12.0, NOTE_HEIGHT));
        note.setAutoresizingMask(wide);
        view.addSubview(&note);
        let open = button(ns_string!("Open"), sel!(openPicked:));
        open.setFrame(rect(SIZE.width - MARGIN - BUTTON.width, 12.0, BUTTON.width, BUTTON.height));
        open.setAutoresizingMask(at_right);
        // Return opens, wherever the keyboard is in the picker.
        open.setKeyEquivalent(ns_string!("\r"));
        view.addSubview(&open);
        Parts { view, search, table, placeholder, remark, open }
    }

    /// `placeholder` is what stands in the list's place.
    pub fn show(&self, placeholder: Option<&str>, remark: Option<Remark>, can_open: bool) {
        self.placeholder.setStringValue(&NSString::from_str(placeholder.unwrap_or("")));
        let (text, colour) = match remark {
            Some(Remark::Problem(text)) => (text, NSColor::systemOrangeColor()),
            Some(Remark::Info(text)) => (text, NSColor::secondaryLabelColor()),
            None => ("", NSColor::secondaryLabelColor()),
        };
        self.remark.setTextColor(Some(&colour));
        self.remark.setStringValue(&NSString::from_str(text));
        // The line is short and cut off in a small window.
        self.remark.setToolTip((!text.is_empty()).then(|| NSString::from_str(text)).as_deref());
        self.open.setEnabled(can_open);
    }
}

fn table(mtm: MainThreadMarker, width: f64) -> Retained<NSTableView> {
    let table = NSTableView::initWithFrame(NSTableView::alloc(mtm), rect(0.0, 0.0, width, 100.0));
    for (name, title, width) in [(APP, "App", APP_WIDTH), (TITLE, "Window", width - APP_WIDTH - 24.0)] {
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &NSString::from_str(name));
        column.setTitle(&NSString::from_str(title));
        column.setMinWidth(80.0);
        column.setWidth(width);
        table.addTableColumn(&column);
    }
    table.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle);
    // A line of text and no more: labels put it at their top.
    table.setRowHeight(17.0);
    table.setAllowsMultipleSelection(false);
    table.setUsesAlternatingRowBackgroundColors(true);
    table.setAccessibilityLabel(Some(ns_string!("Windows on the other Mac")));
    table
}

/// A name in the list, cut where the column ends. `name` is one line.
pub(super) fn cell(mtm: MainThreadMarker, name: &str) -> Retained<NSView> {
    let name = NSString::from_str(name);
    let label = NSTextField::labelWithString(&name, mtm);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label.setToolTip(Some(&name));
    Retained::into_super(Retained::into_super(label))
}
