//! What the hands for a window of a real Mac find when they look, and where
//! their events end up: windows of the made-up Mac that lie on top of each
//! other, the keyboard, menus and dialogs. Nothing of this Mac is asked, and
//! nothing is posted.

use super::log::Log;
use macremote_host::session::hands::WindowHands;
use macremote_host::session::window_input::{Act, OneWindow, Post};
use macremote_host::stage::{CurrentGeometry, Identity, Points, Reports};
use macremote_host::synthetic::SyntheticMac;
use macremote_host::window::{Desktop, Focus, KeysGo, Mac, Point, Rect, Shown, Size, Started, Unmatched};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// All windows stand here, so each covers those behind it.
const CORNER: Point = Point { x: 40.0, y: 30.0 };
const DISPLAY: Rect = Rect { x: 0.0, y: 0.0, width: 4000.0, height: 3000.0 };
/// An app other than the one with the made-up windows.
const OTHER_APP: i32 = 1;

/// An event that was posted, and the window it went to. A key goes to the one
/// that had the keyboard at that moment, anything else to the one on top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posted {
    pub act: Act,
    /// `None`: to another app, or to no window at all.
    pub to: Option<u32>,
    pub locked: bool,
}

/// How the app with the windows behaves.
#[derive(Debug, Clone, Copy, Default)]
pub struct Manners {
    /// Every question is answered this late.
    pub answers_after: Duration,
    /// A window that is asked to come to the front gets there only with `let_rise`.
    pub rises_late: bool,
}

struct State {
    manners: Manners,
    /// A window on its way to the front.
    rising: Option<u32>,
    /// How often a window was asked to come to the front.
    raised: u32,
    /// Front to back. Those it does not name are behind all others.
    order: Vec<u32>,
    /// The app that has the keyboard.
    keyboard: i32,
    dialog: bool,
    /// What a window makes of a size it is asked for.
    resized: fn(Size) -> Size,
}

impl State {
    fn bring_to_front(&mut self, window: u32) {
        self.order.retain(|other| *other != window);
        self.order.insert(0, window);
        self.keyboard = own_pid();
    }
}

#[derive(Clone)]
pub struct Desk {
    mac: SyntheticMac,
    state: Arc<Mutex<State>>,
    pub posted: Log<Posted>,
    /// When the process that all the windows belong to started.
    started: Option<Started>,
    began: Instant,
}

impl Desk {
    pub fn new(mac: SyntheticMac) -> Desk {
        let state = State {
            manners: Manners::default(),
            rising: None,
            raised: 0,
            order: Vec::new(),
            keyboard: OTHER_APP,
            dialog: false,
            resized: |size| size,
        };
        Desk {
            mac,
            state: Arc::new(Mutex::new(state)),
            posted: Log::default(),
            started: Mac::new().started(own_pid()),
            began: Instant::now(),
        }
    }

    pub fn hands(&self, window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports) -> Box<dyn WindowHands> {
        Box::new(OneWindow::new(window, geometry, reports, self.clone(), self.clone()))
    }

    /// The user of that Mac goes on with another window of the same app.
    pub fn steal_focus(&self, by: u32) {
        self.state().bring_to_front(by);
    }

    pub fn set_dialog(&self, open: bool) {
        self.state().dialog = open;
    }

    pub fn set_resized(&self, resized: fn(Size) -> Size) {
        self.state().resized = resized;
    }

    pub fn set_manners(&self, manners: Manners) {
        self.state().manners = manners;
    }

    pub fn raised(&self) -> u32 {
        self.state().raised
    }

    /// As long as the app takes for an answer.
    fn answer(&self) {
        let after = self.state().manners.answers_after;
        if !after.is_zero() {
            std::thread::sleep(after);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// The window that was asked to the front last is there now.
    pub fn let_rise(&self) {
        let mut state = self.state();
        if let Some(window) = state.rising.take() {
            state.bring_to_front(window);
        }
    }

    /// The windows on screen, front to back.
    fn windows(&self) -> Vec<Shown> {
        let order = self.state().order.clone();
        let mut windows: Vec<Shown> = self.mac.with(|world| {
            let on_screen = world.windows.iter().filter(|(_, window)| window.on_screen);
            let shown = on_screen.map(|(number, window)| {
                let Points { width, height } = window.points;
                let bounds = Rect::new(CORNER.x, CORNER.y, width, height);
                Shown { id: *number, pid: own_pid(), layer: 0, bounds, alpha: 1.0 }
            });
            shown.collect()
        });
        windows.sort_by_key(|shown| order.iter().position(|number| *number == shown.id).unwrap_or(usize::MAX));
        windows
    }

    fn at(&self, at: Point) -> Option<u32> {
        self.windows().iter().find(|shown| shown.bounds.contains(at)).map(|shown| shown.id)
    }

    fn typed_into(&self) -> Option<u32> {
        let front = self.windows().first().map(|shown| shown.id);
        front.filter(|_| self.state().keyboard == own_pid())
    }
}

fn own_pid() -> i32 {
    std::process::id() as i32
}

impl Desktop for Desk {
    fn locked(&self) -> bool {
        self.mac.with(|world| world.locked)
    }
    fn started(&self, pid: i32) -> Option<Started> {
        self.started.filter(|_| pid == own_pid())
    }
    fn down_to(&self, window: u32) -> Vec<Shown> {
        let mut windows = self.windows();
        let index = windows.iter().position(|shown| shown.id == window);
        windows.truncate(index.map_or(0, |index| index + 1));
        windows
    }
    fn hit(&self, at: Point) -> Option<u32> {
        self.at(at)
    }
    fn focus(&self, window: &Identity, _sheet_possible: bool) -> Result<Focus, Unmatched> {
        self.answer();
        if self.state().dialog {
            return Ok(Focus::Dialog);
        }
        let front = self.windows().first().map(|shown| shown.id);
        Ok(if front == Some(window.window) { Focus::Window } else { Focus::OtherWindow })
    }
    fn keyboard(&self) -> Option<i32> {
        Some(self.state().keyboard)
    }
    fn keys_go_to(&self, window: &Identity) -> Result<KeysGo, Unmatched> {
        self.answer();
        Ok(match self.typed_into() {
            _ if self.state().keyboard != own_pid() => KeysGo::ToOtherApp,
            Some(front) if front == window.window && !self.state().dialog => KeysGo::ToWindow,
            _ => KeysGo::ToOtherWindow,
        })
    }
    fn is_menu(&self, _popup: &Shown) -> bool {
        false
    }
    fn main_display(&self) -> Rect {
        DISPLAY
    }
    fn raise(&self, window: &Identity) -> Result<(), Unmatched> {
        self.answer();
        let mut state = self.state();
        state.raised += 1;
        if state.manners.rises_late {
            state.rising = Some(window.window);
        } else {
            state.bring_to_front(window.window);
        }
        Ok(())
    }
    fn resize(&self, window: &Identity, to: Size) -> Result<Size, Unmatched> {
        self.answer();
        let resized = self.state().resized;
        let Size { width, height } = resized(to);
        self.mac.with(|world| match world.windows.get_mut(&window.window) {
            Some(window) => {
                window.points = Points { width, height };
                Ok(Size { width, height })
            }
            None => Err(Unmatched::Missing),
        })
    }
    fn now(&self) -> Duration {
        self.began.elapsed()
    }
    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

impl Post for Desk {
    fn post(&mut self, act: &Act) {
        let to = match act {
            Act::Key { .. } => self.typed_into(),
            Act::Move { at, .. } | Act::Button { at, .. } | Act::Scroll { at: Some(at), .. } => self.at(*at),
            Act::Scroll { at: None, .. } => None,
        };
        self.posted.note(Posted { act: *act, to, locked: self.locked() });
    }
    fn pointer(&self) -> Point {
        CORNER
    }
}
