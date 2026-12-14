//! The way from the other threads to the user interface, which lives on the
//! main one.

use super::ui::Ui;
use super::Delegate;
use crate::net;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker};
use objc2_foundation::NSString;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct UiProxy(Arc<MainThreadBound<Retained<Delegate>>>);

impl UiProxy {
    pub fn new(delegate: Retained<Delegate>, mtm: MainThreadMarker) -> UiProxy {
        UiProxy(Arc::new(MainThreadBound::new(delegate, mtm)))
    }

    pub fn on_main(&self, work: impl FnOnce(&Ui) + Send + 'static) {
        let delegate = self.0.clone();
        DispatchQueue::main().exec_async(move || {
            let mtm = MainThreadMarker::new().expect("the main queue runs on the main thread");
            if let Some(ui) = delegate.get(mtm).ivars().ui.get() {
                work(ui);
            }
        });
    }
}

/// Notifications from the network threads.
impl net::Ui for UiProxy {
    fn hello(&self, width: u32, height: u32) {
        self.on_main(move |ui| ui.fit_window(width, height));
    }
    fn status(&self, text: String) {
        self.on_main(move |ui| {
            // Figures from just before a pause would stay for the whole of it.
            if !ui.paused.get() {
                ui.status.setStringValue(&NSString::from_str(&text));
            }
        });
    }
    fn connected(&self, connected: bool) {
        self.on_main(move |ui| ui.on_connected(connected));
    }
    fn failed(&self, error: String) {
        self.on_main(move |ui| ui.show_form(Some(&error)));
    }
    fn sign_in(&self, url: &str) {
        let url = url.to_string();
        self.on_main(move |ui| ui.open_in_browser(&url));
    }
    fn standby(&self) {
        self.on_main(|ui| ui.show_standby());
    }
}
