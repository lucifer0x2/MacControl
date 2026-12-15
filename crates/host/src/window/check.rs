//! `macremote-host window-check PID`: tries on this Mac, with the host's own
//! permissions, what controlling a window rests on. Asks for no permission and
//! opens no socket. Posts no event, unless the names of the files follow that
//! the test apps write what they get to; then it is `delivery` that runs.
//!
//! Only for the test app (`examples/test_windows`), whose windows it raises and
//! resizes; it refuses any other process and prints nothing about others.

use super::access::Access;
use super::aim::{self, Target};
use super::desktop::{Desktop, Mac};
use super::geometry::Size;
use super::handle::Identity;
use super::process::Started;
use super::server::{self, Shown};
use super::{ax, icon, list, process};
use crate::session::window_input::delivery;
use crate::stage::{Seen, Stage, ThisMac};
use crate::{capture, lock};
use objc2::MainThreadMarker;
use std::time::{Duration, Instant};

pub const COMMAND: &str = "window-check";
const TEST_APP: &str = "test_windows";
const ROUNDS: usize = 300;
const IN_FRONT_WITHIN: Duration = Duration::from_secs(1);
const LOOK: Duration = Duration::from_millis(1);
const OUT_OF_SIGHT_WITHIN: Duration = Duration::from_secs(5);
/// Instead of the names of files: see `out_of_sight`.
const OUT_OF_SIGHT: &str = "out-of-sight";
/// How much larger a window is asked to be, in points.
const GROWTH: f64 = 40.0;

pub fn run(rest: &[String]) -> Result<(), String> {
    let [pid, logs @ ..] = rest else { return Err(format!("{COMMAND} takes the pid of the test app")) };
    let pid: i32 = pid.parse().map_err(|_| format!("{pid} is no pid"))?;
    if process::program(pid).as_deref() != Some(TEST_APP) {
        return Err(format!("{COMMAND} is only for the app {TEST_APP}, see crates/host/examples"));
    }
    let started = process::started(pid).ok_or("the test app ended")?;
    server::connect(MainThreadMarker::new().ok_or("not on the main thread")?);
    if logs == [OUT_OF_SIGHT] {
        // One each, as in a session: a `Mac` knows the window it found last.
        let targets: Vec<(Target, Mac)> = of(pid)
            .iter()
            .filter(|window| window.layer == 0)
            .map(|window| (target(window, started), Mac::new()))
            .collect();
        // So that they know them by the time they go.
        for (target, mac) in &targets {
            println!("window {}: {:?}", target.identity.window, mac.focus(&target.identity, false));
        }
        out_of_sight(&targets);
        return Ok(());
    }
    if !logs.is_empty() {
        crate::input::load_keyboard_layout();
        // The first window that the test app opened.
        let first = of(pid).into_iter().filter(|window| window.layer == 0).min_by_key(|window| window.id);
        let target = target(&first.ok_or("the test app has no window")?, started);
        return delivery::run(target, logs);
    }
    println!("accessibility granted: {}", ax::trusted());
    println!("screen recording granted: {}", capture::access_granted(false));
    println!("screen locked: {}", lock::is_locked());
    println!("_AXUIElementGetWindow found: {}", ax::knows_window_numbers());
    heights();

    let windows = of(pid);
    println!("window server, front to back: {}", numbers(&windows));
    println!("ScreenCaptureKit: {}", screen_capture_kit(pid, &windows));
    println!("offered to a viewer: {}", list::windows_of(|app| app == pid).len());
    println!("icon: {:?} bytes", icon::of_app(pid).map(|png| png.len()));

    let mac = Mac::new();
    let targets: Vec<Target> =
        windows.iter().filter(|window| window.layer == 0).map(|window| target(window, started)).collect();
    for target in &targets {
        println!("\nwindow {}", target.identity.window);
        println!("  Accessibility focus: {:?}", mac.focus(&target.identity, true));
        let says = Access::find(&target.identity, || None).map(|window| window.is_full_screen());
        println!("  full screen: by its place {}, by its app {says:?}", list::is_full_screen(&target.identity));
        println!("  takes input: {:?}", aim::controllable(&target.identity, &mac).map(|_| ()));
        println!("  key now: {:?}", aim::key(&target.identity, 0, 0, &mac));
        println!("  click in the middle now: {:?}", aim::pointer(target, 0, 0.5, 0.5, &mac));
        let middle = server::down_to(target.identity.window).last().and_then(|shown| shown.bounds.at(0.5, 0.5));
        // As in a session, from another thread than the one that connected.
        let front = std::thread::scope(|scope| scope.spawn(|| middle.and_then(server::hit)).join());
        println!("  in front there: window {:?}", front.ok().flatten());
        raise(target, &mac);
        resize(target, &mac);
    }
    if let Some(target) = targets.first() {
        time(target, &mac);
    }
    Ok(())
}

/// Clicks are looked up with the height AppKit remembers. If it differs from the
/// display's, a main display has changed without this process hearing of it.
fn heights() {
    let (appkit, display) = (server::first_screen_height(), server::main_display_height());
    println!("screen height: AppKit {appkit:?}, CoreGraphics {display}, the same: {}", appkit == Some(display));
}

/// What tells a window that its app has closed and kept from one that is only
/// out of sight: `window-check.sh` closes, minimises and hides windows meanwhile,
/// and leaves one on another Space.
fn out_of_sight(targets: &[(Target, Mac)]) {
    println!("\nwaiting for windows to go out of sight");
    let began = Instant::now();
    while began.elapsed() < OUT_OF_SIGHT_WITHIN {
        for (target, mac) in targets {
            let window = target.identity;
            let seen = ThisMac.look_at(&window);
            if !matches!(seen, Seen::OnScreen(_)) {
                let has = mac.still_has(&window);
                println!("  window {}: {seen:?}, its app still has it: {has:?}", window.window);
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn target(window: &Shown, started: Started) -> Target {
    let identity = Identity { window: window.id, pid: window.pid, started };
    Target { identity, geometry: 0, size: window.bounds.size() }
}

fn screen_capture_kit(pid: i32, windows: &[Shown]) -> String {
    if !capture::access_granted(false) {
        return "not asked, as macOS would ask the user for the permission".into();
    }
    match capture::window_numbers(pid) {
        Ok(mut theirs) => {
            let mut ours: Vec<u32> = windows.iter().map(|window| window.id).collect();
            theirs.sort_unstable();
            ours.sort_unstable();
            format!("{theirs:?}, the same numbers: {}", theirs == ours)
        }
        Err(problem) => problem,
    }
}

fn of(pid: i32) -> Vec<Shown> {
    server::on_screen().into_iter().filter(|window| window.pid == pid).collect()
}

fn numbers(windows: &[Shown]) -> String {
    let each = windows.iter().map(|w| format!("{} (layer {}, {:?})", w.id, w.layer, w.bounds));
    each.collect::<Vec<_>>().join(", ")
}

/// Each step is looked for on its own: on a locked screen the window may come
/// to the front of its app without anything getting the keyboard.
fn raise(target: &Target, mac: &Mac) {
    let window = target.identity;
    let asked = Instant::now();
    println!("  raise: {:?} in {:?}", mac.raise(&window), asked.elapsed());
    let seen = |what: &str, is_so: &dyn Fn() -> bool| {
        while !is_so() {
            if asked.elapsed() > IN_FRONT_WITHIN {
                return println!("    {what}: not within {IN_FRONT_WITHIN:?}");
            }
            std::thread::sleep(LOOK);
        }
        println!("    {what}: after {:?}", asked.elapsed());
    };
    let first_of = |all: Vec<Shown>| all.into_iter().find(|shown| shown.layer == 0).map(|shown| shown.id);
    seen("in front of the app's windows", &|| first_of(of(window.pid)) == Some(window.window));
    seen("in front of all ordinary windows", &|| first_of(server::on_screen()) == Some(window.window));
    seen("the app's window to type in", &|| mac.focus(&window, true) == Ok(super::access::Focus::Window));
    seen("the app has the keyboard", &|| mac.keyboard() == Some(window.pid));
}

fn resize(target: &Target, mac: &Mac) {
    let larger = Size { width: target.size.width + GROWTH, height: target.size.height + GROWTH };
    let asked = Instant::now();
    println!("  resize by {GROWTH}: {:?} in {:?}", mac.resize(&target.identity, larger), asked.elapsed());
    let shown = server::down_to(target.identity.window).last().map(|window| window.bounds.size());
    println!("    window server: {shown:?}");
    println!("    back: {:?}", mac.resize(&target.identity, target.size));
}

/// What the questions before an event take. The last one counts most: after
/// its answer nothing is checked any more.
fn time(target: &Target, mac: &Mac) {
    let window = target.identity;
    let middle = || server::down_to(window.window).last().and_then(|shown| shown.bounds.at(0.5, 0.5));
    let questions: [(&str, &dyn Fn()); 6] = [
        ("locked", &|| _ = mac.locked()),
        ("stack", &|| _ = mac.down_to(window.window)),
        ("process start", &|| _ = mac.started(window.pid)),
        ("focus", &|| _ = mac.focus(&window, true)),
        ("keyboard", &|| _ = mac.keyboard()),
        ("hit", &{
            let at = middle();
            move || _ = at.and_then(|at| mac.hit(at))
        }),
    ];
    let mut taken = vec![Vec::with_capacity(ROUNDS); questions.len()];
    for _ in 0..ROUNDS {
        for (index, (_, ask)) in questions.iter().enumerate() {
            let asked = Instant::now();
            ask();
            taken[index].push(asked.elapsed());
        }
    }
    println!("\n{ROUNDS} rounds, p50 and p99 in microseconds");
    for ((name, _), times) in questions.iter().zip(&taken) {
        print_times(name, times.clone());
    }
    let total = |parts: &[usize]| (0..ROUNDS).map(|round| parts.iter().map(|part| taken[*part][round]).sum()).collect();
    print_times("before a key", total(&[0, 1, 2, 3, 4]));
    print_times("before a click", total(&[0, 1, 2, 3, 5]));
}

fn print_times(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |percent: usize| times[(times.len() - 1) * percent / 100].as_micros();
    println!("  {name}: {} / {}", at(50), at(99));
}
