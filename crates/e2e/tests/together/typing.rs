//! Text that is typed into a window whose app is slow to answer. What cannot be
//! delivered is dropped, and then everything behind it: a line may stop short,
//! but it never arrives with a hole in it, and never with its Return alone.

use crate::support::desk::{Desk, Manners, Posted};
use crate::support::window::key;
use crate::support::{until, Rig, Setup, Window, LETTER, MODES};
use macremote_host::session::window_input::Act;
use macremote_proto::Control;
use macremote_viewer::net::WindowNews;
use std::time::Duration;

const RETURN: u16 = 36;
/// Together as many letters as there are keys before Return.
const LINES: u16 = 3;
const LETTERS: u16 = RETURN / LINES;
/// Ten keys a second.
const EVERY: Duration = Duration::from_millis(100);
const AT_LAST: Duration = Duration::from_millis(1000);

/// Every letter is another key, so that one that is missing cannot be mistaken.
fn line(number: u16) -> Vec<u16> {
    (number * LETTERS..(number + 1) * LETTERS).chain([RETURN]).collect()
}

fn types(window: &Window, keys: &[u16]) {
    for code in keys {
        window.send(key(*code, true));
        std::thread::sleep(EVERY / 2);
        window.send(key(*code, false));
        std::thread::sleep(EVERY / 2);
    }
}

/// How an app takes a line.
#[derive(Debug, Clone, Copy)]
enum App {
    /// Every answer takes this long.
    Slow(Duration),
    /// One answer after a few letters takes this long, and all others no time.
    Stalls(Duration),
}

impl App {
    fn takes(self, desk: &Desk, window: &Window, text: &[u16]) {
        let answers = |after| desk.set_manners(Manners { answers_after: after, rises_late: false });
        match self {
            App::Slow(after) => {
                answers(after);
                types(window, text);
            }
            App::Stalls(after) => {
                let (first, rest) = text.split_at(4);
                types(window, first);
                answers(after);
                types(window, &rest[..1]);
                answers(Duration::ZERO);
                types(window, &rest[1..]);
            }
        }
    }
}

/// The keys that went down, in order.
fn arrived(desk: &Desk) -> Vec<u16> {
    let pressed = |posted: &Posted| match posted.act {
        Act::Key { code, down: true, .. } => Some(code),
        _ => None,
    };
    desk.posted.with(|posted| posted.iter().filter_map(pressed).collect())
}

fn says_why(news: &WindowNews) -> bool {
    matches!(news, WindowNews::State(_, state) if state.control != Control::Allowed)
}

fn typed_into(app: App, setup: Setup, lines: u16) {
    let rig = Rig::connected(Setup { real_hands: true, ..setup }, false);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    let desk = rig.machine.desk.clone().unwrap();
    for number in 0..lines {
        let (text, before, news) = (line(number), arrived(&desk).len(), window.news.len());
        app.takes(&desk, &window, &text);
        let came = || arrived(&desk)[before..].to_vec();
        let told = || window.news.with(|all| all[news..].iter().any(says_why));
        until("all of it is there, or the viewer hears why not", || came() == text || told());
        // Whatever the app still has to answer is answered by then.
        std::thread::sleep(AT_LAST);
        println!("{app:?}: {} of {} keys", came().len(), text.len());
        assert!(text.starts_with(&came()), "{app:?}: line {number} has a hole: {:?} of {text:?}", came());
        // The user looks up, and goes on when the window takes input again.
        desk.set_manners(Manners::default());
        until("the window takes input again", || window.state().is_some_and(|now| now.control == Control::Allowed));
        let before = arrived(&desk).len();
        types(&window, &[RETURN]);
        until("it does", || arrived(&desk).len() > before);
    }
    assert!(desk.posted.all().iter().all(|posted| posted.to == Some(LETTER)));
    rig.end();
}

/// Each with another way for the video, which makes no difference here.
fn into_each_of(apps: &[App], lines: u16) {
    std::thread::scope(|scope| {
        for (mode, app) in MODES.into_iter().cycle().zip(apps) {
            scope.spawn(move || typed_into(*app, Setup::fake(mode), lines));
        }
    });
}

#[test]
fn a_line_typed_into_a_slow_app_never_arrives_with_a_hole() {
    into_each_of(&[App::Slow(Duration::from_millis(200)), App::Stalls(Duration::from_millis(2300))], 1);
}

#[test]
#[ignore = "takes half a minute"]
fn hw_lines_typed_into_apps_of_every_pace_never_arrive_with_a_hole() {
    // From one that keeps up to one that answers ten times too late.
    let slow = [40, 90, 120, 160, 200, 300, 500, 1000].map(|ms| App::Slow(Duration::from_millis(ms)));
    let stalls = [300, 900, 1500, 1900, 2100, 2300, 2600, 3000, 4000].map(|ms| App::Stalls(Duration::from_millis(ms)));
    into_each_of(&slow, LINES);
    into_each_of(&stalls, LINES);
}
