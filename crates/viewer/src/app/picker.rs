//! The picker: the windows of the host, to find one and open it. It is in the
//! main window while Desktop is off, and in a panel of its own while it is on.

pub(super) mod model;
mod view;

use super::situation::Situation;
use crate::clean::clean;
use crate::net::Link;
use macremote_proto::WindowInfo;
use model::{Model, Remark};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSControl, NSControlTextEditingDelegate, NSSearchFieldDelegate, NSTableColumn, NSTableView, NSTableViewDataSource,
    NSTableViewDelegate, NSTextFieldDelegate, NSTextView, NSView, NSWindowDelegate,
};
use objc2_foundation::{NSIndexSet, NSInteger, NSNotification, NSObject, NSObjectProtocol, NSString};
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;
use view::Parts;
pub(super) use view::SIZE as PICKER_SIZE;

type OnOpen = Box<dyn Fn(&WindowInfo)>;

pub(super) struct Ivars {
    link: Arc<Link>,
    model: RefCell<Model>,
    parts: OnceCell<Parts>,
    /// What to do with the window the user has picked.
    open: OnOpen,
    /// The table is being filled, so the selection changes by itself.
    filling: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `Picker` has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteWindowPicker"]
    #[ivars = Ivars]
    pub(super) struct Picker;

    unsafe impl NSObjectProtocol for Picker {}

    unsafe impl NSTableViewDataSource for Picker {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
            self.ivars().model.borrow().rows().len() as NSInteger
        }
    }

    unsafe impl NSControlTextEditingDelegate for Picker {
        #[unsafe(method(controlTextDidChange:))]
        fn search_changed(&self, _notification: &NSNotification) {
            self.search_again();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &NSControl, _text: &NSTextView, command: Sel) -> bool {
            self.on_command(command)
        }
    }

    unsafe impl NSTextFieldDelegate for Picker {}
    unsafe impl NSSearchFieldDelegate for Picker {}

    unsafe impl NSTableViewDelegate for Picker {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(
            &self,
            _table: &NSTableView,
            column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            self.name_at(column, row)
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, _notification: &NSNotification) {
            if let Some(parts) = self.ivars().parts.get().filter(|_| !self.ivars().filling.get()) {
                let row = usize::try_from(parts.table.selectedRow()).ok();
                self.ivars().model.borrow_mut().select(row);
                self.show_state();
            }
        }
    }

    unsafe impl NSWindowDelegate for Picker {
        /// By the user: the app only takes its panel out of sight.
        #[unsafe(method(windowWillClose:))]
        fn panel_will_close(&self, _notification: &NSNotification) {
            self.say(None);
        }
    }

    impl Picker {
        #[unsafe(method(openPicked:))]
        fn open_picked(&self, _sender: Option<&AnyObject>) {
            self.open();
        }

        /// Not on the header or below the last row.
        #[unsafe(method(rowDoubleClicked:))]
        fn row_double_clicked(&self, _sender: Option<&AnyObject>) {
            if self.ivars().parts.get().is_some_and(|parts| parts.table.clickedRow() >= 0) {
                self.open();
            }
        }

        #[unsafe(method(refreshWindows:))]
        fn refresh_windows(&self, _sender: Option<&AnyObject>) {
            self.ivars().model.borrow_mut().say(None);
            self.ask_again();
        }
    }
);

impl Picker {
    pub fn new(mtm: MainThreadMarker, link: Arc<Link>, open: OnOpen) -> Retained<Picker> {
        let ivars = Ivars { link, model: RefCell::default(), parts: OnceCell::new(), open, filling: Cell::new(false) };
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSObject's initialiser.
        let this: Retained<Picker> = unsafe { msg_send![super(this), init] };
        let parts = Parts::new(mtm, &this);
        // SAFETY: the controls hold the picker weakly, and it is the one that
        // keeps them.
        unsafe {
            parts.table.setDataSource(Some(ProtocolObject::from_ref(&*this)));
            parts.table.setDelegate(Some(ProtocolObject::from_ref(&*this)));
            parts.search.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        }
        let _ = this.ivars().parts.set(parts);
        this.fill();
        this
    }

    pub fn view(&self) -> &NSView {
        &self.parts().view
    }

    /// Where typing goes when the picker comes up.
    pub fn first_responder(&self) -> &NSView {
        &self.parts().search
    }

    /// Brings the picker in line with the link. While the user can see it, the
    /// host is asked for its windows when none are known.
    pub fn update(&self, situation: &Situation, visible: bool) {
        let link = &self.ivars().link;
        let ask = self.ivars().model.borrow_mut().update(situation, link.window_list(), link.open_windows());
        if ask && visible {
            self.ask_again();
        } else {
            self.fill();
        }
    }

    /// The windows may have changed since they were listed.
    pub fn ask_again(&self) {
        let link = &self.ivars().link;
        link.list_windows();
        self.fill();
    }

    /// It stays until the user does something about it: opens a window, asks
    /// for the list again or closes the panel it is in.
    pub fn say(&self, remark: Option<Remark>) {
        self.ivars().model.borrow_mut().say(remark);
        self.show_state();
    }

    /// Another host's windows are none of the next one's business.
    pub fn forget(&self) {
        self.parts().search.setStringValue(&NSString::new());
        *self.ivars().model.borrow_mut() = Model::default();
        self.fill();
    }

    fn search_again(&self) {
        let query = self.parts().search.stringValue().to_string();
        self.ivars().model.borrow_mut().search(&query);
        self.fill();
    }

    /// For tests: as if the user had typed it.
    pub fn type_in(&self, text: &str) {
        self.parts().search.setStringValue(&NSString::from_str(text));
        self.search_again();
    }

    /// The arrows and Return work on the list while the user types. Returns
    /// whether it was one of those.
    fn on_command(&self, command: Sel) -> bool {
        if command == sel!(moveDown:) {
            self.step(1);
        } else if command == sel!(moveUp:) {
            self.step(-1);
        } else if command == sel!(insertNewline:) {
            self.open();
        } else {
            return false;
        }
        true
    }

    fn name_at(&self, column: Option<&NSTableColumn>, row: NSInteger) -> Option<Retained<NSView>> {
        let model = self.ivars().model.borrow();
        let window = model.rows().get(usize::try_from(row).ok()?)?;
        let is_app = column?.identifier().to_string() == view::APP;
        let name = if is_app { &window.app } else { &window.title };
        Some(view::cell(self.mtm(), &clean(name.as_str())))
    }

    fn parts(&self) -> &Parts {
        self.ivars().parts.get().expect("set when it was made")
    }

    fn open(&self) {
        // A copy: opening it changes the model.
        let picked = self.ivars().model.borrow().picked().cloned();
        if let Some(window) = picked {
            (self.ivars().open)(&window);
        }
    }

    fn step(&self, by: isize) {
        {
            let mut model = self.ivars().model.borrow_mut();
            let last = model.rows().len().saturating_sub(1);
            let row = model.selected_row().map_or(0, |row| row.saturating_add_signed(by).min(last));
            model.select(Some(row));
        }
        self.show_selection();
        self.show_state();
    }

    fn fill(&self) {
        self.ivars().filling.set(true);
        self.parts().table.reloadData();
        self.ivars().filling.set(false);
        self.show_selection();
        self.show_state();
    }

    fn show_selection(&self) {
        let row = self.ivars().model.borrow().selected_row();
        self.ivars().filling.set(true);
        let table = &self.parts().table;
        match row {
            Some(row) => {
                table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
                table.scrollRowToVisible(row as NSInteger);
            }
            None => table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSet(), false),
        }
        self.ivars().filling.set(false);
    }

    fn show_state(&self) {
        let model = self.ivars().model.borrow();
        self.parts().show(model.placeholder().as_deref(), model.remark(), model.picked().is_some());
    }
}
