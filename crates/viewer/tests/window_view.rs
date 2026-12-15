//! The window of a remote window, its view and its menu, as AppKit has them. A
//! program of its own rather than a set of tests, because AppKit wants the main
//! thread. Nothing can be seen and no event is posted.

use macremote_proto::{Control, Size, StopReason, ViewKey, ViewOnly, WindowEvent, WindowState};
use macremote_viewer::helper::{Cover, Event};
use macremote_viewer::window::offscreen::{Stroke, Way, Window};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const FIRST: ViewKey = ViewKey { view: 1, generation: 1 };
const SECOND: ViewKey = ViewKey { view: 1, generation: 2 };
const SHIFT: u32 = 1 << 17;
const CONTROL: u32 = 1 << 18;
const OPTION: u32 = 1 << 19;
const COMMAND: u32 = 1 << 20;
const COMMAND_KEY: u16 = 55;

/// Every test that was to run has.
static DONE: AtomicBool = AtomicBool::new(false);

/// AppKit can end the program in the middle, as a user who quits does, and would
/// report success.
extern "C" fn ended() {
    if !DONE.load(Relaxed) {
        eprintln!("\nthe program was ended before its tests were");
        // SAFETY: ends the process at once, whatever else was to happen.
        unsafe { libc::_exit(101) };
    }
}

fn main() {
    // What the usual harness is asked for with `--ignored` and the like.
    if std::env::args().any(|argument| argument == "--ignored" || argument == "--list") {
        return;
    }
    // SAFETY: the function can be called at any time.
    unsafe { libc::atexit(ended) };
    type Test = (&'static str, fn());
    let tests: [Test; 9] = [
        ("what_stays_here_reaches_the_host_on_no_way", what_stays_here_reaches_the_host_on_no_way),
        ("other_keys_do_reach_it", other_keys_do_reach_it),
        (
            "a_resize_cut_off_by_a_lock_leaves_the_window_following",
            a_resize_cut_off_by_a_lock_leaves_the_window_following,
        ),
        ("a_window_stays_where_the_user_put_it", a_window_stays_where_the_user_put_it),
        ("a_tiny_window_can_still_be_held", a_tiny_window_can_still_be_held),
        ("only_the_side_the_user_changed_is_asked_for", only_the_side_the_user_changed_is_asked_for),
        ("typing_goes_on_only_after_a_pause", typing_goes_on_only_after_a_pause),
        (
            "a_line_arrives_without_a_hole_whatever_stood_in_between",
            a_line_arrives_without_a_hole_whatever_stood_in_between,
        ),
        ("names_from_the_host_cannot_turn_ours_around", names_from_the_host_cannot_turn_ours_around),
    ];
    let wanted: Vec<String> = std::env::args().skip(1).filter(|argument| !argument.starts_with('-')).collect();
    for (name, test) in tests {
        if wanted.is_empty() || wanted.iter().any(|part| name.contains(part.as_str())) {
            eprint!("test {name} ... ");
            test();
            eprintln!("ok");
        }
    }
    DONE.store(true, Relaxed);
}

fn state(width: u32, height: u32, resize: Option<u32>) -> WindowState {
    let points = Size::new(width, height).unwrap();
    WindowState { geometry: 1, points, pixels: points, first_frame: 0, control: Control::Allowed, resize }
}

/// A window of 600 × 400 points with its picture.
fn window() -> Window {
    let mut window = Window::new("Notes", "Mail", "studio");
    window.await_picture(FIRST);
    window.set_state(FIRST, state(600, 400, None));
    window.shown(FIRST, 0);
    window.said();
    window
}

/// The keys that went to the host since the last time, and whether down.
fn keys(window: &Window) -> Vec<(u16, bool)> {
    let key = |event| match event {
        Event::Input(_, input) => match input.event {
            WindowEvent::Key { code, down, .. } => Some((code, down)),
            _ => None,
        },
        _ => None,
    };
    window.said().into_iter().filter_map(key).collect()
}

fn what_stays_here_reaches_the_host_on_no_way() {
    let window = window();
    let all = [
        ('q', 12, COMMAND),
        ('q', 12, COMMAND | OPTION),
        ('Q', 12, COMMAND | SHIFT),
        ('Q', 12, COMMAND | OPTION | SHIFT),
        ('q', 12, COMMAND | CONTROL),
        ('h', 4, COMMAND),
        ('h', 4, COMMAND | OPTION),
        ('m', 46, COMMAND),
        ('`', 50, COMMAND),
        ('~', 50, COMMAND | SHIFT),
    ];
    for (character, code, flags) in all {
        for way in [Way::App, Way::Shortcut, Way::Key] {
            if way == Way::App && flags == COMMAND && character == 'q' {
                // The menu quits, and this program with it.
                continue;
            }
            // Command has gone to the host, which nobody can take back.
            window.modifiers(COMMAND_KEY, COMMAND | 8);
            assert_eq!(keys(&window), [(COMMAND_KEY, true)]);
            for repeats in [false, true] {
                window.key(Stroke { character, code, flags, repeats, at: 0.0 }, true, way);
            }
            window.key(Stroke { character, code, flags, repeats: false, at: 0.0 }, false, way);
            assert_eq!(keys(&window), [], "{character} with {flags:#x}, {way:?}");
            // Command is let go first, and the other key comes up without it.
            window.modifiers(COMMAND_KEY, 0);
            window.key(Stroke { character, code, flags: 0, repeats: false, at: 0.0 }, false, Way::Key);
            assert_eq!(keys(&window), [(COMMAND_KEY, false)], "{character} with {flags:#x}, {way:?}");
        }
    }
}

fn other_keys_do_reach_it() {
    let window = window();
    let plain = Stroke { character: 'q', code: 12, flags: 0, repeats: false, at: 0.0 };
    window.key(plain, true, Way::App);
    window.key(plain, false, Way::App);
    assert_eq!(keys(&window), [(12, true), (12, false)], "it is only a letter");
    window.modifiers(COMMAND_KEY, COMMAND | 8);
    for (character, code, flags) in [('s', 1, COMMAND), ('H', 4, COMMAND | SHIFT), ('m', 46, COMMAND | OPTION)] {
        keys(&window);
        window.key(Stroke { character, code, flags, repeats: false, at: 0.0 }, true, Way::Key);
        assert_eq!(keys(&window), [(code, true)], "{character} with {flags:#x}");
    }
}

fn a_resize_cut_off_by_a_lock_leaves_the_window_following() {
    let mut window = window();
    assert_eq!(window.content(), (600.0, 400.0));
    window.resize(800.0, 500.0);
    assert!(window.said().iter().any(|event| matches!(event, Event::Resize { request: 1, .. })));
    // The host's screen is locked before it has answered.
    window.cover(Cover::Stopped(StopReason::Locked));
    window.await_picture(SECOND);
    window.set_state(SECOND, state(600, 400, None));
    window.shown(SECOND, 0);
    assert_eq!(window.content(), (600.0, 400.0), "nobody answers the old request any more");
    window.set_state(SECOND, state(500, 450, None));
    assert_eq!(window.content(), (500.0, 450.0));
    assert!(!window.said().iter().any(|event| matches!(event, Event::Resize { .. })));
}

fn a_window_stays_where_the_user_put_it() {
    let mut window = window();
    window.move_to(40.0, 160.0);
    let corner = window.corner();
    window.cover(Cover::Paused);
    window.await_picture(SECOND);
    window.set_state(SECOND, state(500, 300, None));
    window.shown(SECOND, 0);
    assert_eq!((window.content(), window.corner()), ((500.0, 300.0), corner));
}

fn a_tiny_window_can_still_be_held() {
    let mut window = window();
    window.set_state(FIRST, state(2, 37, None));
    let (width, height) = window.content();
    assert!(width >= 160.0 && height >= 100.0, "{width} x {height}");
    assert!(!window.said().iter().any(|event| matches!(event, Event::Resize { .. })), "that is not for the host");
}

fn only_the_side_the_user_changed_is_asked_for() {
    let mut window = window();
    window.set_state(FIRST, state(100, 500, None));
    assert_eq!(window.content(), (160.0, 500.0));
    window.said();
    window.resize(160.0, 600.0);
    let asked = window.said().into_iter().find_map(|event| match event {
        Event::Resize { points, .. } => Some((points.width(), points.height())),
        _ => None,
    });
    assert_eq!(asked, Some((100, 600)));
}

fn typing_goes_on_only_after_a_pause() {
    let mut window = window();
    let press = |window: &Window| {
        let a = Stroke { character: 'a', code: 0, flags: 0, repeats: false, at: 0.0 };
        window.key(a, true, Way::Key);
        window.key(a, false, Way::Key);
        keys(window)
    };
    let dialog = WindowState { control: Control::ViewOnly(ViewOnly::Dialog), ..state(600, 400, None) };
    let both = [(0, true), (0, false)];
    assert_eq!((press(&window), window.words().as_str()), (both.to_vec(), ""));
    window.set_state(FIRST, dialog);
    assert_eq!(press(&window), []);
    assert!(window.words().contains("dialog"), "{}", window.words());
    // The host hears no key and takes them again, but the user is still typing.
    window.set_state(FIRST, state(600, 400, None));
    for _ in 0..3 {
        window.wait(0.4);
        assert_eq!(press(&window), [], "a text with a hole in it");
        assert!(window.words().contains("not typed"), "the user has to know: {}", window.words());
    }
    window.wait(1.2);
    assert_eq!(window.words(), "", "by itself, once it is over");
    assert_eq!(press(&window), both);

    // Or the user begins anew: with a click, or by coming back.
    for anew in [click as fn(&Window), come_back] {
        window.set_state(FIRST, dialog);
        assert_eq!(press(&window), []);
        window.set_state(FIRST, state(600, 400, None));
        assert_eq!(press(&window), []);
        anew(&window);
        assert_eq!(window.words(), "");
        window.said();
        assert_eq!(press(&window), both);
    }
    // A click that is lost takes what was to be typed there along.
    window.set_state(FIRST, dialog);
    click(&window);
    window.set_state(FIRST, state(600, 400, None));
    assert_eq!(press(&window), []);
}

fn click(window: &Window) {
    window.button(0.5, 0.5, true);
    window.button(0.5, 0.5, false);
}

fn come_back(window: &Window) {
    window.focus(false);
    window.focus(true);
}

/// Types one key every 80 ms and gives back the codes that went out. While the
/// keys from `from` to `to` are typed the window is not what it was.
fn typed(
    window: &mut Window,
    from: u16,
    to: u16,
    change: &dyn Fn(&mut Window),
    back: &dyn Fn(&mut Window),
) -> Vec<u16> {
    for code in 0..30 {
        if code == from {
            change(window);
        }
        if code == to {
            back(window);
        }
        let stroke = Stroke { character: 'a', code, flags: 0, repeats: false, at: 1000.0 + 0.08 * f64::from(code) };
        window.key(stroke, true, Way::Key);
        window.key(stroke, false, Way::Key);
    }
    keys(window).into_iter().filter(|(_, down)| *down).map(|(code, _)| code).collect()
}

fn a_line_arrives_without_a_hole_whatever_stood_in_between() {
    let whole: Vec<u16> = (0..10).collect();
    let reasons = [
        ViewOnly::Dialog,
        ViewOnly::Menu,
        ViewOnly::Behind,
        ViewOnly::Busy,
        ViewOnly::NotOnScreen,
        ViewOnly::NotIdentified,
        ViewOnly::NoPermission,
    ];
    let allowed = |window: &mut Window| window.set_state(FIRST, state(600, 400, None));
    for why in reasons {
        let change = move |window: &mut Window| {
            window.set_state(FIRST, WindowState { control: Control::ViewOnly(why), ..state(600, 400, None) });
        };
        // Less than a second, and more than one, of a line typed in one go.
        for to in [12, 28] {
            assert_eq!(typed(&mut window(), 10, to, &change, &allowed), whole, "{why:?} until {to}");
        }
    }
    let covered = |window: &mut Window| window.cover(Cover::Paused);
    let next = |window: &mut Window| {
        window.await_picture(SECOND);
        window.set_state(SECOND, state(600, 400, None));
        window.shown(SECOND, 0);
    };
    assert_eq!(typed(&mut window(), 10, 12, &covered, &next), whole, "a pause");
}

fn names_from_the_host_cannot_turn_ours_around() {
    let window = Window::new("Invoice \u{202e}oiduts", "Ma\nil\u{2028}x\u{202e}", "studio");
    let texts = [vec![window.title()], window.menu()].concat();
    assert!(texts.iter().any(|text| text.contains("Ma il x")), "{texts:?}");
    for text in texts {
        let steers = |character: char| matches!(character, '\u{202a}'..='\u{202e}' | '\u{2028}' | '\u{2029}');
        assert!(!text.contains(|character: char| character.is_control() || steers(character)), "{text:?}");
    }
    let title = "\u{2068}Invoice oiduts\u{2069} — \u{2068}Ma il x\u{2069} — \u{2068}studio\u{2069}";
    assert_eq!(window.title(), title);
}
