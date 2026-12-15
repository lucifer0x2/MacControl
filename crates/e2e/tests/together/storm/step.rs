//! What can happen in a storm.

use super::{has_ended, Storm};
use crate::support::window::{key, pointer};
use crate::support::{until, Rig, LETTER, PAGE};
use macremote_host::stage::Points;
use macremote_host::synthetic::DISPLAY;
use macremote_proto::{InputEvent, Size};
use macremote_transport::Views;
use macremote_viewer::net::{Listing, Session, Standby};
use std::time::Duration;

impl Storm {
    /// One thing, and at once or a moment later the next one.
    pub fn step(&mut self) {
        if self.window.as_ref().is_some_and(has_ended) {
            self.window = None;
        }
        let what = match self.dice.below(21) {
            0..=2 => self.switch_desktop(),
            3..=5 => self.open_or_close(),
            6..=9 => self.use_them(),
            10..=12 => self.leave_for_a_while(),
            13 | 14 => self.change_the_source(),
            15..=20 => self.break_the_connection(),
            _ => unreachable!("below 21"),
        };
        self.steps.0.push(what);
        let pause = [0, 0, 1, 5, 20, 60][self.dice.below(6) as usize];
        std::thread::sleep(Duration::from_millis(pause));
    }

    fn switch_desktop(&mut self) -> String {
        let rig = &self.rig;
        let on = !rig.link.desktop_wanted();
        if let Some(shown) = self.shown_before_off.take().filter(|_| on) {
            // One may have been with the decoder at that moment.
            let more = rig.desktop.pictures().len() - shown;
            assert!(more <= 1, "{more} pictures of a Desktop that is off");
        }
        let before = rig.link.session();
        rig.link.set_desktop(on);
        self.desktop = rig.link.desktop_wanted();
        // A host without views shows it whatever the user wants.
        assert!(self.desktop == on || before == Session::DesktopOnly, "the switch did not move: {before:?}");
        if !self.desktop {
            until("its picture is gone", || rig.desktop.is_clear());
            self.shown_before_off = Some(rig.desktop.pictures().len());
        }
        format!("Desktop {}, {before:?}", self.desktop)
    }

    fn open_or_close(&mut self) -> String {
        let Storm { rig, dice, window, .. } = self;
        if let Some(open) = window {
            if dice.below(3) > 0 {
                return "nothing".into();
            }
            open.remote.close();
            *window = None;
            return "the window closes".into();
        }
        match rig.link.window_list().listing {
            Listing::Windows(windows) if !windows.is_empty() => {
                let info = &windows[dice.below(windows.len() as u64) as usize];
                let source = if info.title.as_str().ends_with("12") { PAGE } else { LETTER };
                *window = rig.try_open(source, info.handle).ok();
                format!("window {source} is opened: {}", window.is_some())
            }
            _ => {
                rig.link.list_windows();
                "a list is asked for".into()
            }
        }
    }

    fn use_them(&mut self) -> String {
        let Storm { rig, dice, window, .. } = self;
        if dice.below(2) == 0 {
            let (first, second) = (dice.below(2) == 0, dice.below(3) > 0);
            rig.link.set_desktop_focused(first);
            if let Some(window) = window {
                window.remote.set_focused(second);
            }
            return format!("focus: Desktop {first}, window {second}");
        }
        let code = dice.below(60) as u16;
        rig.link.desktop_input(InputEvent::Key { code, down: true, flags: 0 });
        if let Some(window) = window.as_ref().filter(|window| window.state().is_some()) {
            window.send(key(code, true));
            window.send(pointer(0.5, 0.5, (code % 2) as u8));
        }
        "input".into()
    }

    fn leave_for_a_while(&mut self) -> String {
        let Storm { rig, dice, .. } = self;
        if dice.below(3) == 0 {
            let locked = rig.machine.mac.with(|world| {
                world.locked = !world.locked;
                world.locked
            });
            return format!("locked: {locked}");
        }
        if rig.link.standby() == Standby::Off && dice.below(2) == 0 {
            let lock = dice.below(3) == 0;
            rig.link.pause(lock);
            return format!("a break, with a lock: {lock}");
        }
        rig.link.resume();
        "the break is over".into()
    }

    fn change_the_source(&mut self) -> String {
        let Storm { rig, dice, window, .. } = self;
        if dice.below(2) == 0 {
            let source = [DISPLAY, LETTER, PAGE][dice.below(3) as usize];
            rig.machine.mac.with(|world| world.end_captures(source));
            return format!("the captures of {source} end");
        }
        let mut side = || 60 + dice.below(120) as u32;
        let points = Points { width: side().into(), height: side().into() };
        rig.machine.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().points = points);
        if let Some(window) = window {
            let request = side();
            window.remote.resize(window.key(), request, Size::new(side(), side()).unwrap());
        }
        "other sizes".into()
    }

    fn break_the_connection(&mut self) -> String {
        let Storm { rig, dice, .. } = self;
        match dice.below(9) {
            0 => {
                lose(rig);
                "the connection is lost".into()
            }
            1 => {
                rig.link.disconnect();
                assert_eq!(rig.link.session(), Session::None);
                "the user leaves".into()
            }
            2 | 3 => {
                let retry = dice.below(2) == 0;
                rig.link.connect(rig.route.clone(), retry);
                format!("the user connects, tried again: {retry}")
            }
            4 => {
                *rig.route.refuse.lock().unwrap() = dice.below(3) as u32;
                "the next attempts may fail".into()
            }
            5 => {
                let old = dice.below(2) == 0;
                *rig.route.host_views.lock().unwrap() = if old { Views::Off } else { Views::Offered };
                format!("the host is an old one: {old}")
            }
            _ => "nothing".into(),
        }
    }
}

fn lose(rig: &Rig) {
    if let Some(host) = rig.route.hosts.all().last() {
        host.handle.close();
    }
}
