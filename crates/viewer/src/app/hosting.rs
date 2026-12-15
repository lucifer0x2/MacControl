//! The switch for the host on this Mac, on its way to that host and back.

use super::ui::Ui;
use crate::this_mac;

impl Ui {
    /// Shows how the host on this Mac stands, as soon as it has said so.
    pub fn refresh_host_switch(&self) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let access = this_mac::access();
            proxy.on_main(move |ui| {
                if !ui.host_busy.get() {
                    ui.form.host.show(&access);
                }
            });
        });
    }

    /// The user moved the switch: turns the host on this Mac on or off.
    pub fn switch_host(&self) {
        let on = self.form.host.wanted();
        self.host_busy.set(true);
        self.form.host.busy(if on { "Turning on…" } else { "Turning off…" });
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let outcome = this_mac::allow(on);
            let access = this_mac::access();
            proxy.on_main(move |ui| {
                ui.host_busy.set(false);
                match outcome {
                    Ok(()) => ui.form.host.show(&access),
                    Err(problem) => ui.form.host.show_problem(&access, &problem),
                }
            });
        });
    }
}
