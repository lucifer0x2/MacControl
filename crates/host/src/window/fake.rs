//! A Mac made of plain data: two windows of an editor on the same spot and one
//! of another app elsewhere. It can change at any question.

use super::access::{Focus, KeysGo, Unmatched};
use super::ax::Trouble;
use super::desktop::Desktop;
use super::geometry::{Point, Rect, Size};
use super::handle::Identity;
use super::process::Started;
use super::server::{menu_layer, Shown};
use super::silence::Silence;
use macremote_proto::MenuItem;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const EDITOR: i32 = 50;
pub const OTHER: i32 = 60;
pub const LETTER: u32 = 1;
pub const DRAFT: u32 = 2;
pub const CHAT: u32 = 3;
pub const MENU: u32 = 4;

/// The letter and the draft both stand here.
pub const SPOT: Rect = Rect { x: 100.0, y: 100.0, width: 400.0, height: 300.0 };
/// As `Mac` waits for an answer.
const ANSWER_WITHIN: Duration = Duration::from_millis(250);
pub const FOR_EVER: (Duration, Duration) = (Duration::ZERO, Duration::MAX);

pub const DISPLAY: Rect = Rect { x: 0.0, y: 0.0, width: 1500.0, height: 900.0 };

/// What happens right before a question, which are numbered from 1.
pub type Change = Box<dyn Fn(u32, &mut World)>;

#[derive(Clone)]
pub struct World {
    pub locked: bool,
    /// Front to back.
    pub windows: Vec<Shown>,
    pub started: HashMap<i32, Started>,
    /// The window to type in, of each app.
    pub focused: HashMap<i32, u32>,
    pub keyboard: Option<i32>,
    pub dialog: bool,
    pub trouble: Option<Unmatched>,
    /// What lets clicks through.
    pub through: Vec<u32>,
    pub hit_works: bool,
    /// What an app makes of a size it is asked for.
    pub resized: fn(Size) -> Size,
    /// Sizes the window has one after the other, each time it is looked at.
    pub growing: Vec<Size>,
}

impl World {
    /// The letter is in front and has the keyboard.
    pub fn new() -> World {
        World {
            locked: false,
            windows: vec![
                window(CHAT, OTHER, 0, Rect::new(900.0, 100.0, 200.0, 200.0)),
                window(LETTER, EDITOR, 0, SPOT),
                window(DRAFT, EDITOR, 0, SPOT),
            ],
            started: [(EDITOR, Started::at(5)), (OTHER, Started::at(6))].into(),
            focused: [(EDITOR, LETTER), (OTHER, CHAT)].into(),
            keyboard: Some(EDITOR),
            dialog: false,
            trouble: None,
            through: vec![],
            hit_works: true,
            resized: |size| size,
            growing: vec![],
        }
    }

    pub fn window(&mut self, id: u32) -> &mut Shown {
        self.windows.iter_mut().find(|shown| shown.id == id).expect("it is there")
    }

    pub fn close(&mut self, id: u32) {
        self.windows.retain(|shown| shown.id != id);
    }

    /// In front of the windows on its layer, and behind those on higher ones.
    pub fn show(&mut self, window: Shown) {
        let index = self.windows.iter().position(|shown| shown.layer <= window.layer);
        self.windows.insert(index.unwrap_or(self.windows.len()), window);
    }

    /// Brings a window to the front and gives it the keyboard.
    pub fn raise(&mut self, id: u32) {
        let Some(index) = self.windows.iter().position(|shown| shown.id == id) else { return };
        let window = self.windows.remove(index);
        self.show(window);
        self.focused.insert(window.pid, id);
        self.keyboard = Some(window.pid);
    }

    /// Another app's window on top of everything, without the keyboard.
    pub fn cover(&mut self) {
        self.show(window(9, OTHER, 0, SPOT));
    }

    pub fn open_menu(&mut self) {
        self.show(window(MENU, EDITOR, menu_layer(), Rect::new(250.0, 200.0, 100.0, 100.0)));
    }

    /// The window that a click at `at` arrives in.
    pub fn clicked(&self, at: Point) -> Option<u32> {
        let solid = |shown: &&Shown| shown.alpha > 0.0 && !self.through.contains(&shown.id);
        self.windows.iter().filter(solid).find(|shown| shown.bounds.contains(at)).map(|shown| shown.id)
    }

    /// The window that a key typed now arrives in.
    pub fn typed(&self) -> Option<u32> {
        // A menu has the keys of the app it belongs to.
        if self.windows.iter().any(|shown| shown.id == MENU && Some(shown.pid) == self.keyboard) {
            return Some(MENU);
        }
        self.keyboard.and_then(|pid| self.focused.get(&pid).copied())
    }
}

pub fn window(id: u32, pid: i32, layer: i32, bounds: Rect) -> Shown {
    Shown { id, pid, layer, bounds, alpha: 1.0 }
}

pub fn identity(window: u32) -> Identity {
    Identity { window, pid: EDITOR, started: Started::at(5) }
}

pub struct Fake {
    /// Shared with whoever stands for the rest of the Mac.
    pub world: Rc<RefCell<World>>,
    /// The windows that were asked to come to the front.
    pub raised: RefCell<Vec<u32>>,
    /// What comes of that, after so many waits.
    pub raising: (u32, fn(&mut World, u32)),
    pub rising: Cell<Option<(u32, u32)>>,
    pub before: Change,
    pub asked: Cell<u32>,
    pub time: Cell<Duration>,
    /// Real time passes instead of `time`, since then.
    pub clock: Option<Instant>,
    /// How long apps take for each answer.
    pub answers: Duration,
    /// When the app gives none: from when on, and for how long.
    pub hangs: (Duration, Duration),
    /// What the app says about a window that is not on screen.
    pub still_has: Option<bool>,
    pub silence: Silence,
    /// The app's menus, and the paths of the items chosen in them.
    pub menus: Vec<MenuItem>,
    pub chosen: RefCell<Vec<Vec<u16>>>,
}

impl Fake {
    pub fn new(world: World) -> Fake {
        Fake {
            world: Rc::new(RefCell::new(world)),
            raised: RefCell::default(),
            raising: (0, World::raise),
            rising: Cell::new(None),
            before: Box::new(|_, _| {}),
            asked: Cell::new(0),
            time: Cell::new(Duration::ZERO),
            clock: None,
            answers: Duration::ZERO,
            hangs: (Duration::ZERO, Duration::ZERO),
            still_has: None,
            silence: Silence::default(),
            menus: Vec::new(),
            chosen: RefCell::default(),
        }
    }

    /// A Mac on which real time passes, with apps that take so long to answer.
    pub fn slow(world: World, answers: Duration) -> Fake {
        Fake { clock: Some(Instant::now()), answers, ..Fake::new(world) }
    }

    /// An app has to answer first, see `answers`.
    fn ask_app<T>(&self, pid: i32, question: impl FnOnce(&mut World) -> T) -> Result<T, Trouble> {
        self.silence.ask(
            pid,
            || self.now(),
            || {
                let (from, time) = self.hangs;
                let left = from.saturating_add(time).saturating_sub(self.now());
                if self.now() >= from && !left.is_zero() {
                    self.wait_for(left.min(ANSWER_WITHIN));
                    if left > ANSWER_WITHIN {
                        return Err(Trouble::NoAnswer);
                    }
                }
                if !self.answers.is_zero() {
                    self.wait_for(self.answers);
                }
                Ok(self.ask(question))
            },
        )
    }

    fn wait_for(&self, time: Duration) {
        if self.clock.is_some() {
            std::thread::sleep(time);
        } else {
            self.pass(time);
        }
    }

    pub fn change(&self, change: impl FnOnce(&mut World)) {
        change(&mut self.world.borrow_mut());
    }

    pub fn pass(&self, time: Duration) {
        self.time.set(self.time.get() + time);
    }

    fn ask<T>(&self, question: impl FnOnce(&mut World) -> T) -> T {
        self.asked.set(self.asked.get() + 1);
        let mut world = self.world.borrow_mut();
        (self.before)(self.asked.get(), &mut world);
        question(&mut world)
    }

    fn rise(&self, waits: u32, window: u32) {
        self.rising.set((waits > 0).then_some((waits, window)));
        if waits == 0 {
            self.raising.1(&mut self.world.borrow_mut(), window);
        }
    }
}

impl Desktop for Fake {
    fn locked(&self) -> bool {
        self.ask(|world| world.locked)
    }
    fn started(&self, pid: i32) -> Option<Started> {
        self.ask(|world| world.started.get(&pid).copied())
    }
    fn down_to(&self, window: u32) -> Vec<Shown> {
        self.ask(|world| {
            let Some(index) = world.windows.iter().position(|shown| shown.id == window) else { return vec![] };
            if !world.growing.is_empty() {
                let Size { width, height } = world.growing.remove(0);
                world.windows[index].bounds = Rect { width, height, ..world.windows[index].bounds };
            }
            world.windows[..=index].to_vec()
        })
    }
    fn hit(&self, at: Point) -> Option<u32> {
        self.ask(|world| world.clicked(at).filter(|_| world.hit_works))
    }
    fn focus(&self, window: &Identity, _: bool) -> Result<Focus, Unmatched> {
        self.ask_app(window.pid, |world| match (world.trouble, world.dialog) {
            (Some(trouble), _) => Err(trouble),
            (None, true) => Ok(Focus::Dialog),
            _ if world.focused.get(&window.pid) == Some(&window.window) => Ok(Focus::Window),
            _ => Ok(Focus::OtherWindow),
        })?
    }
    fn keyboard(&self) -> Option<i32> {
        self.ask(|world| world.keyboard)
    }
    fn keys_go_to(&self, window: &Identity) -> Result<KeysGo, Unmatched> {
        self.ask_app(window.pid, |world| match world.trouble {
            Some(trouble) => Err(trouble),
            _ if world.keyboard != Some(window.pid) => Ok(KeysGo::ToOtherApp),
            _ if world.typed() == Some(MENU) => Ok(KeysGo::ToMenu),
            _ if world.dialog || world.typed() != Some(window.window) => Ok(KeysGo::ToOtherWindow),
            _ if !world.windows.iter().any(|shown| shown.id == window.window) => Ok(KeysGo::ToOtherWindow),
            _ => Ok(KeysGo::ToWindow),
        })?
    }
    fn still_has(&self, _: &Identity) -> Option<bool> {
        self.still_has
    }
    fn menus(&self, window: &Identity) -> Result<Vec<MenuItem>, Unmatched> {
        Ok(self.ask_app(window.pid, |_| self.menus.clone())?)
    }
    fn press_menu(&self, window: &Identity, path: &[u16], title: &str) -> Result<bool, Unmatched> {
        let item = MenuItem::at(&self.menus, path).filter(|item| item.items.is_empty());
        let there = self.ask_app(window.pid, |_| item.is_some_and(|item| item.title.as_str() == title))?;
        if there {
            self.chosen.borrow_mut().push(path.to_vec());
        }
        Ok(there)
    }
    fn is_menu(&self, popup: &Shown) -> bool {
        self.ask(|_| popup.id == MENU)
    }
    fn main_display(&self) -> Rect {
        DISPLAY
    }
    fn raise(&self, window: &Identity) -> Result<(), Unmatched> {
        self.raised.borrow_mut().push(window.window);
        self.rise(self.raising.0, window.window);
        Ok(())
    }
    fn resize(&self, window: &Identity, to: Size) -> Result<Size, Unmatched> {
        self.ask(|world| {
            if let Some(trouble) = world.trouble {
                return Err(trouble);
            }
            let Size { width, height } = (world.resized)(to);
            let shown = world.window(window.window);
            shown.bounds = Rect { width, height, ..shown.bounds };
            Ok(shown.bounds.size())
        })
    }
    fn now(&self) -> Duration {
        self.clock.map_or(self.time.get(), |clock| clock.elapsed())
    }
    fn wait(&self, time: Duration) {
        self.wait_for(time);
        if let Some((waits, window)) = self.rising.take() {
            self.rise(waits - 1, window);
        }
    }
}
