use super::super::access::Unmatched;
use super::super::ax::Trouble;
use super::super::fake::*;
use super::super::process::Started;
use super::*;

const ESCAPE: u16 = 53;
const LETTER_A: u16 = 0;

fn target(id: u32) -> Target {
    Target { identity: identity(id), geometry: 4, size: SPOT.size() }
}

fn with(change: impl FnOnce(&mut World)) -> Fake {
    let fake = Fake::new(World::new());
    fake.change(change);
    fake
}

fn type_into(id: u32, fake: &Fake) -> Result<(), Refusal> {
    key(&identity(id), LETTER_A, 0, fake)
}

fn click(id: u32, fake: &Fake) -> Result<Point, Refusal> {
    pointer(&target(id), 4, 0.5, 0.5, fake).map(|spot| spot.at)
}

/// What a key and a click in the middle of the letter come to.
fn both(change: impl Fn(&mut World)) -> (Result<(), Refusal>, Result<Point, Refusal>) {
    (type_into(LETTER, &with(&change)), click(LETTER, &with(&change)))
}

fn neither(refusal: Refusal, change: impl Fn(&mut World)) {
    assert_eq!(both(change), (Err(refusal), Err(refusal)));
}

#[test]
fn the_window_in_front_gets_keys_and_clicks() {
    assert_eq!(both(|_| {}), (Ok(()), Ok(Point { x: 299.5, y: 249.5 })));
}

#[test]
fn nothing_goes_to_a_locked_screen() {
    neither(Refusal::Locked, |world| world.locked = true);
}

#[test]
fn on_a_locked_screen_no_window_is_raised_either() {
    for id in [LETTER, DRAFT] {
        let fake = with(|world| world.locked = true);
        assert_eq!(press(&target(id), 4, 0.5, 0.5, &fake), Err(Refusal::Locked));
        assert_eq!(bring_forward(&identity(id), &fake), Err(Refusal::Locked));
        assert_eq!(has_keyboard(&identity(id), &fake), Err(Refusal::Locked));
        assert!(fake.raised.borrow().is_empty());
    }
}

#[test]
fn a_window_that_is_gone_or_another_gets_nothing() {
    neither(Refusal::Gone, |world| world.close(LETTER));
    neither(Refusal::Gone, |world| world.windows.clear());
    neither(Refusal::Replaced, |world| world.window(LETTER).pid = OTHER);
    neither(Refusal::Replaced, |world| world.started = [(EDITOR, Started::at(99))].into());
}

#[test]
fn another_size_matters_to_the_pointer_and_not_to_keys() {
    let (key, click) = both(|world| world.window(LETTER).bounds.width = 500.0);
    assert_eq!((key, click), (Ok(()), Err(Refusal::Stale)), "an app may grow while one types");
    for geometry in [0, 3, 5, u32::MAX] {
        let fake = with(|_| {});
        assert_eq!(pointer(&target(LETTER), geometry, 0.5, 0.5, &fake), Err(Refusal::Stale));
        assert_eq!(press(&target(LETTER), geometry, 0.5, 0.5, &fake), Err(Refusal::Stale));
        assert_eq!(fake.asked.get(), 0, "nothing about the Mac matters then");
    }
}

#[test]
fn a_window_is_opened_in_the_size_it_has_if_it_is_still_the_same() {
    let opened = |change: fn(&mut World)| Target::of(identity(LETTER), 7, &with(change));
    let larger = opened(|world| world.window(LETTER).bounds.width = 500.0).unwrap();
    assert_eq!((larger.geometry, larger.size), (7, Size { width: 500.0, height: 300.0 }));
    assert_eq!(opened(|world| world.locked = true), Err(Refusal::Locked));
    assert_eq!(opened(|world| world.close(LETTER)), Err(Refusal::Gone));
    assert_eq!(opened(|world| world.started = [(EDITOR, Started::at(99))].into()), Err(Refusal::Replaced));
}

#[test]
fn a_window_is_resized_if_it_is_the_same_takes_input_and_stays_on_the_display() {
    let to = Size { width: 640.0, height: 480.0 };
    let resized = |to: Size, change: fn(&mut World)| resize(&identity(LETTER), to, &with(change));
    assert_eq!(resized(to, |_| {}), Ok(to));
    for side in [0.0, -5.0, 1e9, f64::NAN, f64::INFINITY] {
        assert_eq!(resized(Size { width: side, ..to }, |_| {}), Err(Refusal::Nonsense));
        assert_eq!(resized(Size { height: side, ..to }, |_| {}), Err(Refusal::Nonsense));
    }
    let huge = Size { width: 9000.0, height: 9000.0 };
    assert_eq!(resized(huge, |_| {}), Ok(Size { width: 1400.0, height: 800.0 }));
    assert_eq!(resized(to, |world| world.locked = true), Err(Refusal::Locked));
    assert_eq!(resized(to, |world| world.dialog = true), Err(Refusal::Dialog));
    assert_eq!(resized(to, World::open_menu), Err(Refusal::Menu));
    assert_eq!(resized(to, |world| world.started = [(EDITOR, Started::at(99))].into()), Err(Refusal::Replaced));
    let no_access = |world: &mut World| world.trouble = Some(Unmatched::Trouble(Trouble::NoAccess));
    assert_eq!(resized(to, no_access), Err(Refusal::NoAccess));
}

#[test]
fn a_window_that_moved_is_hit_where_it_is_now() {
    let (_, click) = both(|world| world.window(LETTER).bounds.x = 600.0);
    assert_eq!(click, Ok(Point { x: 799.5, y: 249.5 }));
}

#[test]
fn a_drag_counts_from_where_the_window_was_when_it_began() {
    let moved = with(|world| world.window(LETTER).bounds.x = 150.0);
    let drag = |x, y, fake: &Fake| drag(&identity(LETTER), SPOT, x, y, fake);
    assert_eq!(drag(0.5, 0.5, &moved), Ok(Point { x: 299.5, y: 249.5 }), "or it would run away from the pointer");
    let there = with(|_| {});
    assert_eq!(drag(7.0, -2.0, &there), Ok(Point { x: 499.0, y: 100.0 }), "outside is the edge");
    assert_eq!(drag(f32::NAN, 0.0, &there), Err(Refusal::Nonsense));
    assert_eq!(drag(0.5, 0.5, &with(World::cover)), Err(Refusal::Covered));
    assert_eq!(drag(0.5, 0.5, &with(|world| world.close(LETTER))), Err(Refusal::Gone));
    let larger = with(|world| world.window(LETTER).bounds.width = 500.0);
    assert!(drag(0.5, 0.5, &larger).is_ok(), "it may be what the drag is for");
}

#[test]
fn a_position_that_is_none_is_refused() {
    for (x, y) in [(f32::NAN, 0.5), (0.5, f32::INFINITY)] {
        assert_eq!(pointer(&target(LETTER), 4, x, y, &with(|_| {})), Err(Refusal::Nonsense));
    }
}

#[test]
fn keys_go_only_to_the_window_with_the_keyboard_and_clicks_to_what_is_in_front() {
    let (key, click) = both(|world| world.keyboard = Some(OTHER));
    assert_eq!((key, click.is_ok()), (Err(Refusal::OtherApp), true), "a click may go to an app in the back");
    let (key, _) = both(|world| world.keyboard = None);
    assert_eq!(key, Err(Refusal::OtherApp), "nobody knows where the keys go");
    let (key, _) = both(|world| *world.focused.get_mut(&EDITOR).unwrap() = DRAFT);
    assert_eq!(key, Err(Refusal::OtherWindow), "the one that looks the same");
    assert_eq!(both(World::cover), (Ok(()), Err(Refusal::Covered)));
}

#[test]
fn of_two_windows_alike_only_the_one_in_front_gets_the_click() {
    let fake = with(|_| {});
    assert_eq!(click(DRAFT, &fake), Err(Refusal::Covered));
    assert_eq!(type_into(DRAFT, &fake), Err(Refusal::OtherWindow));
}

#[test]
fn an_open_menu_takes_only_escape_and_clicks_beside_it() {
    let fake = with(World::open_menu);
    assert_eq!(type_into(LETTER, &fake), Err(Refusal::Menu));
    assert_eq!(key(&identity(LETTER), ESCAPE, 0, &fake), Ok(()));
    assert_eq!(key(&identity(LETTER), ESCAPE, 0x10_0000, &fake), Err(Refusal::Menu), "with Command");
    assert_eq!(click(LETTER, &fake), Err(Refusal::Menu), "on the menu, which the viewer does not show");
    assert!(pointer(&target(LETTER), 4, 0.1, 0.1, &fake).is_ok(), "beside it");
    assert_eq!(press(&target(LETTER), 4, 0.5, 0.5, &fake), Err(Refusal::Menu));
    assert_eq!(bring_forward(&identity(LETTER), &fake), Err(Refusal::Menu));
    assert!(fake.raised.borrow().is_empty(), "raising would not help");
    fake.change(|world| world.keyboard = Some(OTHER));
    assert_eq!(key(&identity(LETTER), ESCAPE, 0, &fake), Err(Refusal::OtherApp));
}

#[test]
fn a_list_of_completions_is_no_menu_and_another_apps_menu_is_not_ours() {
    for (id, pid) in [(40, EDITOR), (MENU, OTHER)] {
        let popup = window(id, pid, menu_layer(), Rect::new(250.0, 200.0, 100.0, 100.0));
        let fake = with(|world| world.show(popup));
        assert_eq!(type_into(LETTER, &fake), Ok(()));
        assert_eq!(click(LETTER, &fake), Err(Refusal::Covered));
        assert!(controllable(&identity(LETTER), &fake).is_ok());
    }
}

#[test]
fn what_lets_clicks_through_does_not_cover() {
    let overlay = window(21, OTHER, 25, DISPLAY);
    let through = |world: &mut World| {
        world.show(overlay);
        world.through.push(overlay.id);
    };
    assert!(both(through).1.is_ok());
    assert_eq!(both(|world| world.show(overlay)).1, Err(Refusal::Covered));
}

#[test]
fn going_by_the_order_alone_only_the_cursor_and_see_through_windows_do_not_cover() {
    let in_front = |shown: Shown| {
        both(move |world| {
            world.hit_works = false;
            world.show(shown);
        })
        .1
    };
    assert!(in_front(window(20, 1, cursor_layer(), DISPLAY)).is_ok());
    assert!(in_front(Shown { alpha: 0.0, ..window(20, 1, 25, DISPLAY) }).is_ok());
    assert_eq!(in_front(window(20, 1, 25, DISPLAY)), Err(Refusal::Covered), "rather too careful");
}

#[test]
fn a_dialog_keeps_both_out() {
    neither(Refusal::Dialog, |world| world.dialog = true);
}

#[test]
fn without_a_sure_accessibility_window_there_is_no_control() {
    for (trouble, refusal) in [
        (Unmatched::Trouble(Trouble::NoAccess), Refusal::NoAccess),
        (Unmatched::Trouble(Trouble::NoAnswer), Refusal::NoAnswer),
        (Unmatched::Trouble(Trouble::Gone), Refusal::Gone),
        (Unmatched::Ambiguous, Refusal::Ambiguous),
        (Unmatched::Missing, Refusal::Ambiguous),
    ] {
        neither(refusal, |world| world.trouble = Some(trouble));
        let fake = with(|world| world.trouble = Some(trouble));
        assert_eq!(controllable(&identity(LETTER), &fake), Err(refusal));
        assert_eq!(bring_forward(&identity(LETTER), &fake), Err(refusal));
        assert!(fake.raised.borrow().is_empty(), "raising would not help");
    }
    let behind = with(|world| world.keyboard = Some(OTHER));
    assert!(controllable(&identity(DRAFT), &behind).is_ok(), "whatever is in front");
}

#[test]
fn a_press_raises_a_covered_window_and_then_goes_there() {
    for waits in [0, 1, 7] {
        let fake = Fake { raising: (waits, World::raise), ..with(|_| {}) };
        assert!(press(&target(DRAFT), 4, 0.5, 0.5, &fake).is_ok(), "in front after {waits} waits");
        assert_eq!(*fake.raised.borrow(), [DRAFT]);
        assert_eq!(type_into(DRAFT, &fake), Ok(()));
    }
    let front = with(|_| {});
    assert!(press(&target(LETTER), 4, 0.5, 0.5, &front).is_ok());
    assert!(front.raised.borrow().is_empty(), "it is there already");
}

#[test]
fn a_raise_is_over_in_time_however_slowly_the_app_answers() {
    for answers in [0, 20, 100, 200, 250] {
        let fake = Fake { raising: (0, |_, _| {}), answers: Duration::from_millis(answers), ..with(|_| {}) };
        assert_eq!(press(&target(DRAFT), 4, 0.5, 0.5, &fake), Err(Refusal::Covered));
        let took = fake.time.get();
        // The look before it, and one that had just begun.
        assert!(took <= RAISE_AT_MOST + Duration::from_millis(2 * answers + 10), "{answers} ms each: {took:?}");
    }
}

#[test]
fn a_press_is_refused_if_the_window_does_not_come_to_the_front() {
    let stays = Fake { raising: (0, |_, _| {}), ..with(|_| {}) };
    assert_eq!(press(&target(DRAFT), 4, 0.5, 0.5, &stays), Err(Refusal::Covered));
    assert_eq!(stays.raised.borrow().len(), 1, "asked once");
    let closes = Fake { raising: (3, World::close), ..with(|_| {}) };
    assert_eq!(press(&target(DRAFT), 4, 0.5, 0.5, &closes), Err(Refusal::Gone));
    let locks = Fake { raising: (2, |world, _| world.locked = true), ..with(|_| {}) };
    assert_eq!(bring_forward(&identity(DRAFT), &locks), Err(Refusal::Locked));
}

/// Whatever changes while the questions are asked: if the event is let through,
/// the change came after the question about it.
#[test]
fn a_change_during_the_check_is_seen_up_to_the_last_question() {
    let questions = |change: fn(&mut World), check: &dyn Fn(&Fake) -> bool| {
        let calm = with(|_| {});
        assert!(check(&calm));
        let last = calm.asked.get();
        let disturbed = |when| {
            let before = move |question, world: &mut World| {
                if question == when {
                    change(world);
                }
            };
            Fake { before: Box::new(before), ..with(|_| {}) }
        };
        (last, (1..=last).filter(|when| check(&disturbed(*when))).collect::<Vec<u32>>())
    };
    let typed = |fake: &Fake| type_into(LETTER, fake).is_ok();
    let clicked = |fake: &Fake| click(LETTER, fake).is_ok();
    assert_eq!(questions(|world| world.keyboard = Some(OTHER), &typed), (5, vec![]));
    assert_eq!(questions(World::cover, &clicked), (5, vec![]));
    assert_eq!(questions(|world| world.close(LETTER), &clicked), (5, vec![]), "the window below would get it");
    // The lock screen comes as an app with the keyboard and a window in front,
    // so the last question finds it too.
    let locks = |world: &mut World| {
        world.locked = true;
        world.keyboard = Some(OTHER);
        world.cover();
    };
    assert_eq!(questions(locks, &typed), (5, vec![]));
    assert_eq!(questions(locks, &clicked), (5, vec![]));
    // And if it did not, the one before would.
    assert_eq!(questions(|world| world.locked = true, &typed), (5, vec![5]));
    assert_eq!(questions(|world| world.locked = true, &clicked), (5, vec![5]));
    // Nor does another window of the same app or an open menu get a key: the last
    // question is where keys go, whatever has them.
    assert_eq!(questions(|world| world.raise(DRAFT), &typed), (5, vec![]));
    assert_eq!(questions(World::open_menu, &typed), (5, vec![]));
}
