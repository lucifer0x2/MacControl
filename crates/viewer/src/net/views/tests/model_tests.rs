//! What the user, the host and the lock screen do in random orders, against a
//! model of a host: whatever the order, the host must run just what is wanted,
//! and get input only for the view it was told has the focus.

use super::super::*;
use super::host::{size, Host, Sink, Told};
use crate::net::Standby;
use macremote_proto::{Control, StopReason, WindowEvent, WindowHandle, WindowInput, WindowState};
use std::collections::BTreeMap;

const ORDERS: u64 = 150;
const STEPS: usize = 60;

const KEY: InputEvent = InputEvent::Key { code: 1, down: true, flags: 0 };
const WINDOW_KEY: WindowEvent = WindowEvent::Key { code: 2, down: true, flags: 0 };

/// The same numbers for the same seed, so that a failure comes again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// The host as its messages leave it.
#[derive(Default)]
struct Model {
    /// The running generation of each view.
    running: BTreeMap<u16, u32>,
    highest: BTreeMap<u16, u32>,
    focus: Option<ViewKey>,
    paused: bool,
    locked: bool,
    inputs: usize,
}

impl Model {
    fn runs(&self, key: ViewKey) -> bool {
        self.running.get(&key.view) == Some(&key.generation)
    }

    fn window(&self) -> Option<ViewKey> {
        self.running
            .iter()
            .map(|(view, generation)| ViewKey { view: *view, generation: *generation })
            .find(|key| !key.is_desktop())
    }

    fn stop(&mut self, key: ViewKey) {
        if self.runs(key) {
            self.running.remove(&key.view);
        }
        self.focus = self.focus.filter(|focus| *focus != key);
    }

    fn hears(&mut self, message: Message, at: &str) {
        match message {
            Message::StartView(StartView { key, .. }) => {
                assert!(!self.paused, "a start during a pause, {at}");
                assert!(key.is_desktop() || !self.locked, "a window behind the lock screen, {at}");
                let before = self.highest.insert(key.view, key.generation);
                assert!(before.is_none_or(|before| before < key.generation), "an old generation, {at}");
                self.running.insert(key.view, key.generation);
            }
            Message::StopView(key) => self.stop(key),
            Message::FocusView(key) => {
                assert!(key.is_none_or(|key| self.runs(key)), "the focus for what does not run, {at}");
                self.focus = key;
            }
            Message::Pause { .. } => {
                self.paused = true;
                self.running.clear();
                self.focus = None;
            }
            Message::Resume => self.paused = false,
            Message::View { key, message } if matches!(*message, Message::Input(_) | Message::WindowInput(_)) => {
                assert!(self.runs(key) && self.focus == Some(key), "input for {key}, {at}");
                self.inputs += 1;
            }
            _ => {}
        }
    }
}

/// The user, whose windows have the focus one at a time.
struct User {
    link: Arc<Link>,
    window: Option<RemoteWindow>,
    /// The number of the view whose window has it, 1 for any window.
    focused: Option<u16>,
}

impl User {
    fn opens_a_window(&mut self) {
        if self.window.is_none() {
            let open = OpenWindow { handle: WindowHandle(3), sink: Sink::new().0, news: Box::new(|_| {}) };
            self.window = self.link.open_window(open).ok();
        }
    }

    fn closes_it(&mut self) {
        if let Some(window) = self.window.take() {
            self.focused = self.focused.filter(|focused| *focused == DESKTOP);
            window.close();
        }
    }

    fn says_of_the_focus(&self, view: u16, focused: bool) {
        match (view, &self.window) {
            (DESKTOP, _) => self.link.set_desktop_focused(focused),
            (_, Some(window)) => window.set_focused(focused),
            _ => {}
        }
    }

    /// What loses the focus may say so before or after the other has gained it.
    fn turns_to(&mut self, view: u16, loss_first: bool) {
        if view != DESKTOP && self.window.is_none() {
            return;
        }
        let other = self.focused.replace(view).filter(|other| *other != view);
        let loss = |now: bool| other.filter(|_| now).into_iter().for_each(|other| self.says_of_the_focus(other, false));
        loss(loss_first);
        self.says_of_the_focus(view, true);
        loss(!loss_first);
    }

    /// In both windows, though only one can have the keyboard.
    fn types(&self, key: Option<ViewKey>) {
        self.link.desktop_input(KEY);
        if let (Some(window), Some(key)) = (&self.window, key) {
            window.input(key, WindowInput { geometry: 1, event: WINDOW_KEY });
        }
    }
}

/// The host's screen is locked or not from now on, and it says so.
fn locks(host: &mut Host, model: &mut Model, dice: &mut Dice, locked: bool) {
    model.locked = locked;
    if let Some(key) = model.window().filter(|_| locked) {
        model.stop(key);
        // It may say so of the window as well, before or not at all in time.
        if dice.roll(2) == 0 {
            host.says(Message::ViewStopped { key, reason: StopReason::Locked });
        }
    }
    host.locks(locked);
}

fn lets_the_window_be_used(host: &mut Host, key: ViewKey) {
    let points = size(8, 6);
    host.says(Message::ViewStarted { key, pixels: points });
    let (control, resize) = (Control::Allowed, None);
    let state = WindowState { geometry: 1, points, pixels: points, first_frame: 0, control, resize };
    host.says(Message::WindowState(state).in_view(key));
    host.is_heard();
}

fn step(host: &mut Host, model: &mut Model, user: &mut User, dice: &mut Dice, what: u64) {
    let link = user.link.clone();
    let in_use = link.standby() == Standby::Off && !model.paused;
    match what {
        0 | 1 => link.set_desktop(what == 0),
        2 => link.pause(false),
        3 if model.paused && link.standby() == Standby::Pausing => {
            host.says(Message::Paused { first_frame: 9, clipboard_sent: 0, locked: model.locked, lock_failed: false });
            host.waits_for(Told::Standby);
        }
        4 => link.resume(),
        5 if !model.paused && link.standby() != Standby::Off => {
            host.says(Message::Resumed { locked: model.locked });
            host.waits_for(Told::Standby);
        }
        6 | 7 if in_use => locks(host, model, dice, what == 6),
        8 => user.opens_a_window(),
        9 => user.closes_it(),
        10 | 11 => user.turns_to(u16::from(what == 10), dice.roll(2) == 0),
        12 => {
            if let Some(key) = model.window() {
                lets_the_window_be_used(host, key);
            }
        }
        _ => {}
    }
}

#[test]
fn in_whatever_order_things_happen_the_host_runs_what_is_wanted() {
    let mut inputs = 0;
    for seed in 1..=ORDERS {
        let mut dice = Dice(seed * 7919);
        let mut host = Host::new();
        let mut user = User { link: host.link.clone(), window: None, focused: None };
        let mut model = Model::default();
        host.is_heard();
        let mut done = Vec::new();
        for _ in 0..STEPS {
            let what = dice.roll(13);
            done.push(what);
            let at = format!("seed {seed} after {done:?}");
            step(&mut host, &mut model, &mut user, &mut dice, what);
            host.sent.messages().into_iter().for_each(|message| model.hears(message, &at));
            user.types(model.window());
            host.sent.messages().into_iter().for_each(|message| model.hears(message, &at));

            let link = &user.link;
            let desktop = model.running.contains_key(&DESKTOP);
            assert_eq!(desktop, link.desktop_wanted() && !model.paused, "Desktop, {at}");
            let due = user.window.is_some() && !model.paused && !model.locked && link.standby() == Standby::Off;
            assert_eq!(model.window().is_some(), due, "the window, {at}");
            let focus = match user.focused {
                Some(DESKTOP) => desktop.then_some(DESKTOP),
                Some(_) => model.window().map(|key| key.view),
                None => None,
            };
            assert_eq!(model.focus.map(|key| key.view), focus, "the focus, {at}");
        }
        inputs += model.inputs;
    }
    assert!(inputs > 1000, "the orders came to little: {inputs}");
}
