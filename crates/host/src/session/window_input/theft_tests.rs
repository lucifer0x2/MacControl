//! Somebody else uses the Mac at the same time: other windows take the keyboard,
//! cover the target or take its place between any two questions, and now and
//! then between the last one and the delivery.

use super::*;
use crate::input::fingers::{Act, Post};
use crate::window::fake::{identity, Change, Fake, World, CHAT, DRAFT, EDITOR, LETTER, MENU, OTHER};
use crate::window::Point;
use crate::window::Started;
use macremote_proto::buttons::{LEFT, RIGHT};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const EVENTS: usize = 30_000;
const SEED: u64 = 20_261_215;
const ESCAPE: u16 = 53;

/// SplitMix64, so that a failure can be repeated.
struct Dice(Cell<u64>);

impl Dice {
    fn roll(&self, sides: u64) -> u64 {
        self.0.set(self.0.get().wrapping_add(0x9E37_79B9_7F4A_7C15));
        let mut z = self.0.get();
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % sides
    }
}

fn disturb(world: &mut World, dice: &Dice) {
    let covered = world.windows.iter().any(|shown| shown.id == 9);
    match dice.roll(9) {
        0 => world.keyboard = Some(OTHER),
        1 => world.raise(DRAFT),
        2 => world.raise(CHAT),
        3 if !covered => world.cover(),
        4 => world.close(LETTER),
        // The same numbers, another process.
        5 => drop(world.started.insert(EDITOR, Started::at(99)).is_some()),
        6 => {
            world.locked = true;
            world.keyboard = Some(OTHER);
            world.cover();
        }
        7 if !world.windows.iter().any(|shown| shown.id == MENU) => world.open_menu(),
        _ => world.dialog = true,
    }
}

#[derive(Default)]
struct Seen {
    posted: usize,
    /// The change came after the last question.
    in_the_gap: usize,
    /// One question had been answered, and the next was still being asked.
    between_questions: usize,
    keys: Vec<u16>,
    buttons: usize,
}

/// The rest of the Mac: it knows where an event really arrives.
struct Witness {
    world: Rc<RefCell<World>>,
    dice: Rc<Dice>,
    seen: Rc<RefCell<Seen>>,
    /// Whether something changed since the first question about this event.
    disturbed: Rc<Cell<bool>>,
    /// Whether something changed since the last one. One event may be several
    /// to post: two buttons, or a move to where it scrolls.
    in_the_gap: Rc<Cell<bool>>,
}

impl Witness {
    fn goes_astray(&self, act: &Act) -> bool {
        let world = self.world.borrow();
        let arrives = match *act {
            Act::Key { code: ESCAPE, .. } if world.typed() == Some(MENU) => Some(LETTER),
            Act::Key { .. } => world.typed(),
            Act::Move { at, .. } | Act::Button { at, .. } | Act::Scroll { at: Some(at), .. } => world.clicked(at),
            Act::Scroll { at: None, .. } => panic!("scrolls wherever the pointer is"),
        };
        arrives != Some(LETTER) || world.started[&EDITOR] != Started::at(5)
    }
}

impl Post for Witness {
    fn post(&mut self, act: &Act) {
        let mut seen = self.seen.borrow_mut();
        seen.posted += 1;
        match *act {
            Act::Key { code, down: true, .. } => {
                seen.keys.retain(|held| *held != code);
                seen.keys.push(code);
            }
            Act::Key { code, .. } => {
                assert!(seen.keys.contains(&code), "let go of a key that was not pressed");
                seen.keys.retain(|held| *held != code);
            }
            Act::Button { down: true, .. } => seen.buttons += 1,
            Act::Button { .. } => seen.buttons -= 1,
            _ => {}
        }
        if act.lets_go() {
            return;
        }
        if !self.in_the_gap.get() && self.dice.roll(50) == 0 && !self.goes_astray(act) {
            disturb(&mut self.world.borrow_mut(), &self.dice);
            self.in_the_gap.set(true);
        }
        if !self.goes_astray(act) {
            return;
        }
        if self.in_the_gap.get() {
            seen.in_the_gap += 1;
        } else {
            assert!(self.disturbed.get(), "nothing had changed since it was checked: {act:?}");
            let world = self.world.borrow();
            assert!(!world.locked, "the screen was locked at the last question: {act:?}");
            let elsewhere = |at| world.clicked(at) != Some(LETTER);
            if let Act::Move { at, .. } | Act::Button { at, .. } | Act::Scroll { at: Some(at), .. } = *act {
                assert!(!elsewhere(at), "another window was there at the last question: {act:?}");
            } else {
                assert_eq!(world.keyboard, Some(EDITOR), "another app had the keyboard at the last question");
            }
            seen.between_questions += 1;
        }
    }
    fn pointer(&self) -> Point {
        Point { x: 0.0, y: 0.0 }
    }
}

fn any_event(dice: &Dice) -> WindowEvent {
    let place = || dice.roll(120) as f32 / 100.0 - 0.1;
    let code = [0, 1, 2, 55, ESCAPE][dice.roll(5) as usize];
    match dice.roll(6) {
        0 | 1 => WindowEvent::Key { code, down: true, flags: 0 },
        2 => WindowEvent::Key { code, down: false, flags: 0 },
        3 => WindowEvent::Scroll { x: place(), y: place(), dx: 0.0, dy: 1.0, precise: true },
        _ => {
            let buttons = [0, 0, LEFT, LEFT, RIGHT, LEFT | RIGHT][dice.roll(6) as usize];
            WindowEvent::Pointer { x: place(), y: place(), buttons, clicks: dice.roll(2) as u8 }
        }
    }
}

#[test]
fn whatever_others_do_meanwhile_only_the_gap_after_the_check_lets_an_event_astray() {
    let dice = Rc::new(Dice(Cell::new(SEED)));
    let seen = Rc::new(RefCell::new(Seen::default()));
    let (disturbed, in_the_gap) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
    let mut fake = Fake::new(World::new());
    let before: Change = {
        let (dice, disturbed, in_the_gap) = (dice.clone(), disturbed.clone(), in_the_gap.clone());
        Box::new(move |_, world| {
            in_the_gap.set(false);
            if dice.roll(40) == 0 {
                disturb(world, &dice);
                disturbed.set(true);
            }
        })
    };
    fake.before = before;
    let witness = Witness {
        world: fake.world.clone(),
        dice: dice.clone(),
        seen: seen.clone(),
        disturbed: disturbed.clone(),
        in_the_gap,
    };
    let geometry = Arc::new(CurrentGeometry::default());
    geometry.set(Geometry { number: 4, points: macremote_proto::Size::new(400, 300).unwrap() });
    let mut hands = OneWindow::new(identity(LETTER), geometry, Box::new(|_| {}), fake, witness);

    for _ in 0..EVENTS {
        disturbed.set(false);
        hands.act(WindowInput { geometry: 4, event: any_event(&dice) });
        match dice.roll(12) {
            0 => hands.desktop.change(|world| *world = World::new()),
            1 => hands.focus_gained(),
            2 => hands.look(),
            3 => {
                hands.let_go();
                let seen = seen.borrow();
                assert!(seen.keys.is_empty() && seen.buttons == 0, "something stayed down");
            }
            _ => {}
        }
    }
    let seen = seen.borrow();
    println!(
        "{EVENTS} events, {} posted, astray: {} in the gap after the check, {} between two of its questions",
        seen.posted, seen.in_the_gap, seen.between_questions
    );
    assert!(seen.posted > EVENTS / 10 && seen.in_the_gap > 0, "the test tries too little");
}
