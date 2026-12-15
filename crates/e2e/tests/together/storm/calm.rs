//! How everything has to be once it is calm again.

use super::{has_ended, Storm};
use crate::support::typist::{arrived, held, Held};
use crate::support::window::key;
use crate::support::{until, Rig, LETTER, PAGE};
use macremote_host::session::ViewState;
use macremote_host::synthetic::DISPLAY;
use macremote_transport::Views;
use macremote_viewer::net::{Desktop, Session, Standby};
use std::time::Duration;

/// Connected to a host with views, whose screen is there for everybody.
fn in_use(rig: &Rig) -> bool {
    let link = &rig.link;
    // The viewer may not have noticed yet that the last connection was cut.
    let alive = rig.route.hosts.all().last().is_some_and(|host| !host.handle.is_closed());
    alive && link.connected() && rig.views() && link.standby() == Standby::Off && !link.locked()
}

impl Storm {
    /// Nothing happens any more, and nothing moves.
    pub fn calm(&mut self) {
        let rig = &self.rig;
        *rig.route.host_views.lock().unwrap() = Views::Offered;
        *rig.route.refuse.lock().unwrap() = 0;
        until("the connection is there", || {
            // A break with a lock may only now get to the host.
            rig.machine.mac.with(|world| world.locked = false);
            rig.link.resume();
            let old = rig.link.connected() && rig.link.session() == Session::DesktopOnly;
            if old || !rig.link.wants_a_host() {
                rig.link.connect(rig.route.clone(), true);
                std::thread::sleep(Duration::from_millis(50));
            }
            in_use(rig)
        });
        if self.window.as_ref().is_some_and(has_ended) {
            self.window = None;
        }
        self.check_desktop();
        self.check_window();
    }

    fn check_desktop(&self) {
        let rig = &self.rig;
        if !self.desktop {
            until("Desktop is off", || {
                let state = rig.host().monitor.view(0).map(|view| view.state);
                state.is_none_or(|state| matches!(state, ViewState::Stopped(_)))
            });
            until("its picture is gone", || rig.desktop.is_clear());
            assert_eq!(rig.link.desktop(), Desktop::Off);
            return assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).running), 0);
        }
        until("Desktop is on", || rig.link.desktop() == Desktop::On);
        let current = || {
            rig.desktop
                .latest()
                .is_some_and(|picture| picture.key.is_some_and(|key| key.generation == rig.host().view(0).generation))
        };
        until("a picture of the newest generation", current);
        rig.desktop.more(2);
        rig.machine.mac.with(|world| world.source(DISPLAY).still = true);
        rig.is_up_to_date(&rig.desktop, DISPLAY, "calm");
    }

    fn check_window(&self) {
        let rig = &self.rig;
        let Some(window) = &self.window else {
            assert_eq!(rig.link.open_windows(), 0);
            let running = || rig.machine.mac.with(|world| world.source(LETTER).running + world.source(PAGE).running);
            return until("no window is captured", || running() == 0);
        };
        until("the window is back, or has ended", || has_ended(window) || window.in_step().is_some());
        if has_ended(window) {
            return;
        }
        rig.link.set_desktop_focused(false);
        window.remote.set_focused(true);
        window.ready();
        let before = arrived(&rig.machine.mac.did(), window.source).len();
        until("it takes input", || {
            window.send(key(99, true));
            window.send(key(99, false));
            arrived(&rig.machine.mac.did(), window.source).len() >= before + 2
        });
        window.screen.more(2);
        rig.machine.mac.with(|world| world.source(window.source).still = true);
        rig.is_up_to_date(&window.screen, window.source, "calm");
        window.remote.set_focused(false);
        until("nothing is held", || held(&rig.machine.mac.did()) == Held::default());
    }
}
