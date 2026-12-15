//! What becomes of a text while the app is slow, silent or not the one with the
//! keyboard: it arrives whole or without its end, never with a hole in it.

use super::tests::{start, COMMAND};
use super::*;
use crate::input::fingers::Act;
use crate::window::fake::{World, DRAFT, EDITOR, LETTER, MENU, OTHER};
use macremote_proto::buttons::LEFT;
use macremote_proto::{Control, ViewOnly};
use std::cell::Cell;
use std::rc::Rc;

const COMMAND_KEY: u16 = 55;
const PAUSE: Duration = Duration::from_secs(1);
const SESSIONS: u64 = 1500;
const KEYS: usize = 60;

/// SplitMix64, so that a failure can be repeated.
#[derive(Clone)]
struct Dice(Rc<Cell<u64>>);

impl Dice {
    fn roll(&self, sides: u64) -> u64 {
        self.0.set(self.0.get().wrapping_add(0x9E37_79B9_7F4A_7C15));
        let mut z = self.0.get();
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % sides
    }
    fn ms(&self, from: u64, to: u64) -> Duration {
        Duration::from_millis(from + self.roll(to - from))
    }
}

/// A key as the user pressed it. Each has a code of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pressed {
    code: u16,
    flags: u32,
    at: Duration,
}

/// Something happens to the Mac, mostly nothing good.
fn disturb(world: &mut World, dice: &Dice) {
    match dice.roll(8) {
        0 => world.raise(DRAFT),
        1 => world.keyboard = Some(OTHER),
        2 => world.dialog = true,
        3 if !world.windows.iter().any(|shown| shown.id == MENU) => world.open_menu(),
        _ => {
            (world.dialog, world.keyboard) = (false, Some(EDITOR));
            world.close(MENU);
            world.raise(LETTER);
        }
    }
}

/// One user at one window. Returns what was typed, in texts that a pause or a
/// click keeps apart, how many keys of each arrived, and whether keys were lost.
fn session(seed: u64) -> (Vec<(Vec<Pressed>, usize)>, bool) {
    let dice = Dice(Rc::new(Cell::new(seed)));
    let (mut hands, recorder, reported) = start();
    let others = dice.clone();
    hands.desktop.before = Box::new(move |_, world| {
        if others.roll(120) == 0 {
            disturb(world, &others);
        }
    });
    hands.focus_gained();
    let (mut texts, mut text) = (Vec::new(), Vec::<Pressed>::new());
    let (mut arrived, mut told, mut lost) = (0, Control::Allowed, false);
    // Since a click that was lost, and for as long as the user goes on typing.
    let mut barred = None::<Duration>;
    let mut arrives = hands.desktop.now();
    for number in 0..KEYS {
        arrives += if dice.roll(12) == 0 { dice.ms(1001, 2500) } else { dice.ms(20, 250) };
        // What came before may have taken longer than that.
        while hands.desktop.now() < arrives {
            let step = (arrives - hands.desktop.now()).min(Duration::from_millis(250));
            hands.desktop.pass(step);
            hands.look();
        }
        if dice.roll(6) == 0 {
            hands.desktop.answers = if dice.roll(2) == 0 { Duration::ZERO } else { dice.ms(1, 400) };
        }
        if dice.roll(25) == 0 {
            hands.desktop.hangs = (hands.desktop.now(), dice.ms(100, 5000));
        }
        let pause = text.last().is_none_or(|last| arrives >= last.at + PAUSE);
        if pause && !text.is_empty() {
            texts.push((std::mem::take(&mut text), std::mem::take(&mut arrived)));
        }
        if dice.roll(40) == 0 {
            for buttons in [LEFT, 0] {
                hands.happened = Some(Moment { at: arrives, until: arrives + KEYS_WAIT });
                let event = WindowEvent::Pointer { x: 0.1, y: 0.1, buttons, clicks: 1 };
                hands.act(WindowInput { geometry: 4, event });
            }
            let clicked = recorder.take().iter().any(|act| matches!(act, Act::Button { down: true, .. }));
            if !text.is_empty() {
                texts.push((std::mem::take(&mut text), std::mem::take(&mut arrived)));
            }
            barred = (!clicked).then_some(arrives);
        }
        barred = barred.filter(|last| arrives < *last + PAUSE).map(|_| arrives);
        let shortcut = dice.roll(10) == 0;
        let codes = if shortcut { vec![COMMAND_KEY, 100 + number as u16] } else { vec![100 + number as u16] };
        let flags = if shortcut { COMMAND } else { 0 };
        let mut send = |hands: &mut super::tests::TestHands, code, down, flags| {
            hands.happened = Some(Moment { at: arrives, until: arrives + KEYS_WAIT });
            hands.act(WindowInput { geometry: 4, event: WindowEvent::Key { code, down, flags } });
            for report in reported.try_iter() {
                if let Report::Control(control) = report {
                    told = control;
                }
            }
            let typed = recorder.take().iter().any(|act| match *act {
                Act::Key { code: typed, down: true, flags: with } => {
                    assert_eq!((typed, with), (code, flags), "another key than was pressed, seed {seed}");
                    true
                }
                _ => false,
            });
            assert!(!typed || down);
            if down && !typed {
                lost = true;
                assert_ne!(told, Control::Allowed, "nobody was told that a key is lost, seed {seed}");
            }
            typed
        };
        for code in &codes {
            let before = text.len();
            text.push(Pressed { code: *code, flags, at: arrives });
            if send(&mut hands, *code, true, flags) {
                assert_eq!(arrived, before, "a hole before {:?}, seed {seed}: {text:?}", text[before]);
                assert_eq!(barred, None, "typed where the user had clicked away from, seed {seed}");
                arrived += 1;
            }
        }
        for code in codes.iter().rev() {
            send(&mut hands, *code, false, if *code == COMMAND_KEY { 0 } else { flags });
        }
    }
    texts.push((text, arrived));
    hands.let_go();
    (texts, lost)
}

#[test]
fn a_text_arrives_whole_or_without_its_end_and_the_viewer_is_told() {
    let (mut whole, mut cut, mut lost) = (0, 0, 0);
    for seed in 0..SESSIONS {
        let (texts, some_lost) = session(seed);
        lost += usize::from(some_lost);
        for (text, arrived) in texts {
            if arrived == text.len() {
                whole += 1;
            } else {
                cut += 1;
            }
        }
    }
    println!("{SESSIONS} sessions, {lost} of them with lost keys: {whole} texts whole, {cut} without their end");
    assert!(whole > 1000 && cut > 1000, "the test tries too little");
}

fn key(hands: &mut super::tests::TestHands, code: u16, down: bool, flags: u32) {
    hands.act(WindowInput { geometry: 4, event: WindowEvent::Key { code, down, flags } });
}

fn typed(code: u16, down: bool, flags: u32) -> Act {
    Act::Key { code, down, flags }
}

const Q: u16 = 12;
const A: u16 = 0;

#[test]
fn a_shortcut_never_loses_or_gains_its_command() {
    let (mut hands, recorder, _) = start();
    // Command is lost, as another window has the keyboard.
    hands.desktop.change(|world| world.keyboard = Some(OTHER));
    key(&mut hands, COMMAND_KEY, true, COMMAND);
    hands.desktop.change(|world| world.keyboard = Some(EDITOR));
    key(&mut hands, Q, true, COMMAND);
    key(&mut hands, Q, false, COMMAND);
    assert_eq!(recorder.take(), [], "Q goes with it");
    // Still held a second later, it is a Q with Command and not a letter.
    hands.desktop.pass(PAUSE);
    key(&mut hands, Q, true, COMMAND);
    key(&mut hands, Q, false, COMMAND);
    key(&mut hands, COMMAND_KEY, false, 0);
    assert_eq!(recorder.take(), [typed(Q, true, COMMAND), typed(Q, false, COMMAND)]);

    // Command is down when something else is lost, and the user lets go of it.
    key(&mut hands, COMMAND_KEY, true, COMMAND);
    hands.desktop.change(|world| world.keyboard = Some(OTHER));
    key(&mut hands, Q, true, COMMAND);
    hands.desktop.change(|world| world.keyboard = Some(EDITOR));
    key(&mut hands, COMMAND_KEY, false, 0);
    hands.desktop.pass(PAUSE);
    key(&mut hands, A, true, 0);
    let acts = [typed(COMMAND_KEY, true, COMMAND), typed(COMMAND_KEY, false, 0), typed(A, true, 0)];
    assert_eq!(recorder.take(), acts, "a letter and not everything selected");
}

#[test]
fn a_key_that_repeats_keeps_a_text_cut_off_until_it_is_let_go() {
    let (mut hands, recorder, _) = start();
    key(&mut hands, A, true, 0);
    hands.desktop.change(|world| world.dialog = true);
    key(&mut hands, A, true, 0);
    hands.desktop.change(|world| world.dialog = false);
    for _ in 0..40 {
        hands.desktop.pass(Duration::from_millis(50));
        key(&mut hands, A, true, 0);
    }
    key(&mut hands, A, false, 0);
    assert_eq!(recorder.take(), [typed(A, true, 0), typed(A, false, 0)], "let go when the first was lost");
    hands.desktop.pass(PAUSE);
    key(&mut hands, A, true, 0);
    assert_eq!(recorder.take(), [typed(A, true, 0)]);
}

#[test]
fn escape_still_closes_the_menu_that_keeps_a_text_out() {
    const ESCAPE: u16 = 53;
    let (mut hands, recorder, _) = start();
    hands.desktop.change(World::open_menu);
    key(&mut hands, A, true, 0);
    key(&mut hands, ESCAPE, true, 0);
    hands.desktop.change(|world| world.close(MENU));
    key(&mut hands, ESCAPE, false, 0);
    key(&mut hands, Q, true, 0);
    assert_eq!(recorder.take(), [typed(ESCAPE, true, 0), typed(ESCAPE, false, 0)], "and the rest stays out");
}

#[test]
fn a_click_or_the_focus_begins_a_new_text() {
    for focus in [false, true] {
        let (mut hands, recorder, reported) = start();
        hands.desktop.change(|world| world.raise(DRAFT));
        key(&mut hands, A, true, 0);
        assert_eq!(reported.try_iter().last(), Some(Report::Control(Control::ViewOnly(ViewOnly::Behind))));
        if focus {
            hands.focus_gained();
        } else {
            let event = WindowEvent::Pointer { x: 0.5, y: 0.5, buttons: LEFT, clicks: 1 };
            hands.act(WindowInput { geometry: 4, event });
        }
        recorder.take();
        key(&mut hands, Q, true, 0);
        assert_eq!(recorder.take(), [typed(Q, true, 0)], "no pause is needed");
    }
}

#[test]
fn what_is_typed_after_a_lost_click_is_lost_with_it() {
    let (mut hands, recorder, reported) = start();
    hands.desktop.raising = (0, |_, _| {});
    hands.focus_gained();
    hands.desktop.change(World::cover);
    reported.try_iter().count();
    for buttons in [LEFT, 0] {
        let event = WindowEvent::Pointer { x: 0.5, y: 0.5, buttons, clicks: 1 };
        hands.act(WindowInput { geometry: 4, event });
    }
    assert_eq!(reported.try_iter().count(), 0, "no key is lost yet");
    recorder.take();
    key(&mut hands, A, true, 0);
    assert_eq!(recorder.take(), [], "the window has the keyboard, but the text was meant for another place in it");
    assert_eq!(reported.try_iter().last(), Some(Report::Control(Control::ViewOnly(ViewOnly::Behind))));
}

#[test]
fn a_click_between_two_texts_waits_for_the_app_as_they_do() {
    let (mut hands, recorder, _) = start();
    hands.desktop.hangs = (hands.desktop.now(), Duration::from_millis(1500));
    let at = hands.desktop.now();
    let events = [
        WindowEvent::Key { code: A, down: true, flags: 0 },
        WindowEvent::Key { code: A, down: false, flags: 0 },
        WindowEvent::Pointer { x: 0.0, y: 0.0, buttons: LEFT, clicks: 1 },
        WindowEvent::Pointer { x: 0.0, y: 0.0, buttons: 0, clicks: 1 },
        WindowEvent::Key { code: Q, down: true, flags: 0 },
    ];
    for event in events {
        hands.happened = Some(Moment { at, until: at + KEYS_WAIT });
        hands.act(WindowInput { geometry: 4, event });
    }
    let acts = recorder.take();
    assert!(
        matches!(
            acts[..],
            [
                Act::Key { code: A, down: true, .. },
                Act::Key { code: A, down: false, .. },
                Act::Button { down: true, .. },
                Act::Button { down: false, .. },
                Act::Key { code: Q, down: true, .. }
            ]
        ),
        "{acts:?}"
    );
}

#[test]
fn what_is_typed_right_after_a_click_waits_for_the_window_to_get_the_keyboard() {
    let (mut hands, recorder, _) = start();
    // In front, but its app is not active: that comes with the click, and later.
    hands.desktop.change(|world| world.keyboard = Some(OTHER));
    let event = WindowEvent::Pointer { x: 0.5, y: 0.5, buttons: LEFT, clicks: 1 };
    hands.act(WindowInput { geometry: 4, event });
    let arrives = hands.desktop.now() + Duration::from_millis(200);
    recorder.take();
    let asked = hands.desktop.asked.get();
    hands.desktop.before = Box::new(move |question, world| {
        if question > asked + 20 {
            world.keyboard = Some(EDITOR);
        }
    });
    key(&mut hands, A, true, 0);
    assert_eq!(recorder.take(), [typed(A, true, 0)]);
    assert!(hands.desktop.now() < arrives);
}
