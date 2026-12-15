use super::*;

const VIEW: ViewKey = ViewKey { view: 1, generation: 1 };
const NEXT: ViewKey = ViewKey { view: 1, generation: 2 };
const ALLOWED: Option<Control> = Some(Control::Allowed);
const MENU: Option<Control> = Some(Control::ViewOnly(ViewOnly::Menu));
const A: (u16, u32) = (0, 0);
const ESCAPE: (u16, u32) = (53, 0);
/// Everything a window can be, with and without a picture.
const STATES: [Option<Control>; 9] = [
    None,
    ALLOWED,
    Some(Control::ViewOnly(ViewOnly::NoPermission)),
    Some(Control::ViewOnly(ViewOnly::NotIdentified)),
    Some(Control::ViewOnly(ViewOnly::Dialog)),
    Some(Control::ViewOnly(ViewOnly::NotOnScreen)),
    MENU,
    Some(Control::ViewOnly(ViewOnly::Behind)),
    Some(Control::ViewOnly(ViewOnly::Busy)),
];

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// Times in milliseconds, all for one view.
fn press(pause: &mut Pause, at: u64, control: Option<Control>) -> bool {
    pause.press(ms(at), Some(VIEW), control, A)
}

#[test]
fn whatever_keeps_one_key_back_keeps_back_all_up_to_a_pause() {
    for state in STATES.into_iter().filter(|state| *state != ALLOWED) {
        let mut pause = Pause::default();
        assert!(press(&mut pause, 0, ALLOWED), "{state:?}");
        assert!(!press(&mut pause, 100, state));
        // It takes keys again at once, but the user is still typing.
        for at in [200, 900, 1800, 2799] {
            assert!(!press(&mut pause, at, ALLOWED), "{state:?} at {at}");
        }
        assert!(press(&mut pause, 3799, ALLOWED) && press(&mut pause, 3800, ALLOWED), "{state:?}");
    }
}

#[test]
fn a_window_that_took_nothing_while_nobody_typed_takes_the_first_key_again() {
    let mut pause = Pause::default();
    assert!(press(&mut pause, 0, ALLOWED));
    assert!(press(&mut pause, 100, ALLOWED), "a dialog came and went in between");
    assert_eq!(pause.left(ms(100)), None);
}

#[test]
fn escape_closes_a_menu_and_does_not_end_the_pause() {
    let mut pause = Pause::default();
    let escape = |pause: &mut Pause, at| pause.press(ms(at), Some(VIEW), MENU, ESCAPE);
    assert!(escape(&mut pause, 0), "and does not begin one");
    assert!(press(&mut pause, 100, ALLOWED));
    assert!(!press(&mut pause, 200, MENU));
    assert!(escape(&mut pause, 1000));
    assert!(!press(&mut pause, 1900, ALLOWED), "the user has not stopped");
    assert!(!pause.press(ms(2000), Some(VIEW), ALLOWED, ESCAPE), "without a menu it is a key like others");
}

#[test]
fn a_click_or_the_focus_begins_something_new() {
    let mut pause = Pause::default();
    assert!(!press(&mut pause, 0, MENU));
    pause.ends();
    assert!(press(&mut pause, 10, ALLOWED));
    assert_eq!(pause.left(ms(10)), None);
}

#[test]
fn a_click_that_is_lost_takes_what_is_typed_after_it_along() {
    let mut pause = Pause::default();
    assert!(press(&mut pause, 0, ALLOWED));
    pause.lost_click(ms(100));
    assert_eq!(pause.left(ms(100)), None, "no key is missing yet");
    assert!(!press(&mut pause, 200, ALLOWED), "it was meant for another place");
    assert_eq!(pause.left(ms(200)), Some(STOPPED));
}

#[test]
fn what_was_sent_to_a_view_that_has_ended_counts_as_kept_back() {
    let mut pause = Pause::default();
    let press = |pause: &mut Pause, at, view| pause.press(ms(at), Some(view), ALLOWED, A);
    assert!(press(&mut pause, 0, VIEW));
    // The host was locked and unlocked; nobody knows what became of the first.
    assert!(!press(&mut pause, 900, NEXT) && !press(&mut pause, 1800, NEXT));
    assert!(press(&mut pause, 2800, NEXT) && press(&mut pause, 2900, NEXT));
    // Whoever holds Shift for the next letter has not stopped.
    let mut pause = Pause::default();
    assert!(press(&mut pause, 0, VIEW));
    pause.any_key(ms(900));
    assert!(!press(&mut pause, 1500, NEXT));
}

#[test]
fn keys_that_had_to_wait_do_not_seem_to_come_after_a_pause() {
    let mut pause = Pause::default();
    assert!(!press(&mut pause, 0, None));
    // This Mac was busy for two seconds, so by now the label is gone.
    assert_eq!(pause.left(ms(2000)), None);
    assert!(!press(&mut pause, 80, ALLOWED), "it was pressed right after the first");
}

#[test]
fn it_is_said_for_as_long_as_it_lasts() {
    let mut pause = Pause::default();
    press(&mut pause, 0, None);
    assert_eq!(pause.left(ms(300)), Some(ms(700)));
    pause.any_key(ms(500));
    assert_eq!(pause.left(ms(600)), Some(ms(900)), "Shift for the next letter");
    assert_eq!(pause.left(ms(1500)), None);
    pause.any_key(ms(1700));
    assert_eq!(pause.left(ms(1800)), None, "Shift alone begins nothing");
}

/// The same numbers every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// A key as the user sees it.
struct Typed {
    /// The user had stopped, clicked or come back since the key before.
    anew: bool,
    arrived: bool,
}

/// One session: the window changes at random while somebody types. The way to the
/// host is already at the next view some time before the window hears of it, and
/// loses what is still sent to the last.
fn session(dice: &mut Dice) -> Vec<Typed> {
    let (mut pause, mut now, mut keys) = (Pause::default(), 10_000, Vec::new());
    let (mut window, mut way, mut state) = (1, 1, ALLOWED);
    let mut anew = true;
    let mut last = 0;
    for _ in 0..60 {
        match dice.roll(20) {
            0 | 1 => state = STATES[dice.roll(9) as usize],
            2 | 3 => state = ALLOWED,
            4 => way += 1,
            5 if window != way => (window, state) = (way, None),
            6 if state.is_some_and(Control::takes_pointer) => {
                pause.ends();
                anew = true;
            }
            7 if dice.roll(3) == 0 => {
                pause.ends();
                anew = true;
            }
            8 => {
                now += 20 + dice.roll(1200);
                pause.any_key(ms(now));
                anew |= now >= last + 1000;
                last = now;
            }
            _ => {
                now += if dice.roll(8) == 0 { 1000 + dice.roll(800) } else { 20 + dice.roll(400) };
                let view = Some(ViewKey { view: 1, generation: window });
                anew |= now >= last + 1000;
                last = now;
                if state == MENU && dice.roll(3) == 0 {
                    assert!(pause.press(ms(now), view, state, ESCAPE), "it always closes the menu");
                    continue;
                }
                let sent = pause.press(ms(now), view, state, A);
                assert!(!sent || state == ALLOWED);
                keys.push(Typed { anew, arrived: sent && window == way });
                anew = false;
            }
        }
    }
    keys
}

#[test]
fn what_arrives_is_the_text_without_whole_tails() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let (mut arrived, mut kept, mut resumed) = (0, 0, 0);
    for round in 0..20_000 {
        let mut missing = false;
        for (at, key) in session(&mut dice).iter().enumerate() {
            assert!(key.anew || !(missing && key.arrived), "round {round}: a hole before key {at}");
            resumed += u32::from(missing && key.arrived);
            missing = !key.arrived;
            *if key.arrived { &mut arrived } else { &mut kept } += 1;
        }
    }
    let enough = arrived > 100_000 && kept > 100_000 && resumed > 10_000;
    assert!(enough, "{arrived} arrived, {kept} were kept back, {resumed} times it went on: that tries too little");
}
