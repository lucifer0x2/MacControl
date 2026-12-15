//! The reader thread: reaches the host the user wants, again and again if it
//! has to, and serves one connection after the other.

use super::serve::Ended;
use super::signin::SignIn;
use super::target::Wanted;
use super::{Dial, Link, Ui, WindowEnd};
use macremote_transport::{Connection, Views, ViewsMissing};
use std::io;
use std::sync::Arc;
use std::time::Instant;

const LOST_ON_A_BREAK: &str = "The connection ended while it was paused. Connect again to go on.";

impl Link {
    pub(super) fn read_forever(&self, ui: Arc<dyn Ui>) {
        let epoch = Instant::now();
        loop {
            let Wanted { route, generation, retry } = self.target.wait();
            let mut reached = false;
            while self.target.holds(generation) {
                ui.status(format!("Opening a direct path to {}…", route.host()));
                let sign_in = SignIn::new(ui.clone(), self.target.clone(), generation);
                match self.dial(&*route, generation, sign_in.clone()) {
                    // Disconnect or another host while this one was being reached.
                    Ok(connection) if !self.target.holds(generation) => connection.handle.close(),
                    Ok(connection) => {
                        reached = true;
                        let ended = self.serve(connection, generation, &*ui, epoch);
                        self.after_connection(generation, ended, &*ui);
                    }
                    Err(_) if !self.target.holds(generation) => {}
                    Err(error) if ViewsMissing::caused(&error) => {
                        eprintln!("no connection: {error}");
                        self.target.give_up(generation);
                        ui.views_missing();
                    }
                    Err(error) if sign_in.left_open() || (!reached && !retry) => {
                        eprintln!("no connection: {error}");
                        self.target.give_up(generation);
                        ui.failed(error.to_string());
                    }
                    Err(error) => {
                        eprintln!("no connection: {error}");
                        ui.status(format!("No connection: {error}"));
                    }
                }
                self.target.pause(generation, route.pause());
            }
        }
    }

    /// Never with Desktop on the screen of a user who has it switched off.
    fn dial(&self, route: &dyn Dial, generation: u64, sign_in: Arc<SignIn>) -> io::Result<Connection> {
        let views = if self.desktop_wanted() { Views::Offered } else { Views::Required };
        let connection = route.dial(views, &|line| eprintln!("{line}"), sign_in)?;
        // It may have been switched off since, or the user has left.
        let still_wanted = || self.target.holds(generation);
        if !connection.has_views() && !self.accept_desktop_only(still_wanted) {
            connection.handle.close();
            return Err(io::Error::new(io::ErrorKind::Unsupported, ViewsMissing));
        }
        Ok(connection)
    }

    fn after_connection(&self, generation: u64, ended: Ended, ui: &dyn Ui) {
        ui.connected(false);
        let lost = self.target.holds(generation);
        if lost && ended.on_a_break {
            // Another connection would wake the host's display and show its
            // screen while nobody is here.
            eprintln!("{LOST_ON_A_BREAK}");
            self.target.give_up(generation);
            ui.failed(LOST_ON_A_BREAK.to_string());
        } else {
            if lost && ended.with_windows {
                ui.window_ended(WindowEnd::Disconnected);
            }
            ui.standby();
            ui.status(if lost { "Connection lost" } else { "Not connected" }.to_string());
        }
    }
}
