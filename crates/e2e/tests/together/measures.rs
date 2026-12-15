//! What it costs, on this Mac and over loopback, with pictures that are drawn
//! for it. That says how the programs do with two views instead of one, and
//! nothing about the real path, real content or a real display: the bitrate
//! never meets a limit, and no picture waits for a screen to be drawn.
//!
//! `cargo test --release -p macremote-e2e -- --ignored --nocapture --test-threads=1 measure_`

use crate::support::machine::Machine;
use crate::support::screen::{Picture, Screen};
use crate::support::window::key;
use crate::support::{until, Rig, Setup, LETTER, MODES};
use macremote_host::session::VideoMode;
use macremote_host::synthetic::Did;
use std::time::{Duration, Instant};

const RUN: Duration = Duration::from_secs(30);
const ROUNDS: usize = 30;

/// The median, the 95th percentile and the longest, in milliseconds.
fn spread(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |percent: usize| times[(times.len() - 1) * percent / 100].as_secs_f64() * 1e3;
    format!("{:5.1} / {:5.1} / {:5.1} ms of {}", at(50), at(95), at(100), times.len())
}

/// User and system time of this process so far: host, viewer, drawing and all.
fn processor_time() -> Duration {
    // SAFETY: a struct of numbers, for which all zeroes is a value, and which
    // the call fills in.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut usage), 0);
        usage
    };
    let time = |time: libc::timeval| Duration::new(time.tv_sec as u64, time.tv_usec as u32 * 1000);
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// From the moment the capture hands a picture over until it is decoded.
fn delays(machine: &Machine, pictures: &[Picture]) -> Vec<Duration> {
    pictures.iter().map(|picture| picture.at - machine.drawn(picture.mark).unwrap().at).collect()
}

fn run(mode: VideoMode, desktop: bool, with_window: bool) {
    let rig = Rig::connected(Setup::hardware(mode), desktop);
    let window = with_window.then(|| rig.open(LETTER));
    if let Some(window) = &window {
        window.remote.set_focused(true);
        window.ready();
    }
    if desktop {
        rig.desktop.more(1);
    }
    // Past the start, when nothing is known of the path yet.
    std::thread::sleep(Duration::from_secs(5));
    let host = rig.host();
    let mut views: Vec<(&str, u16, Screen)> = Vec::new();
    views.extend(desktop.then(|| ("Desktop", 0, rig.desktop.clone())));
    views.extend(window.as_ref().map(|window| ("window", 1, window.screen.clone())));
    let before: Vec<_> = views.iter().map(|(_, view, screen)| (screen.seen.len(), host.view(*view))).collect();
    let (started, used) = (Instant::now(), processor_time());
    std::thread::sleep(RUN);
    let (used, took) = (processor_time() - used, started.elapsed().as_secs_f64());
    let names: Vec<&str> = views.iter().map(|(name, ..)| *name).collect();
    println!("{mode:?}, {}: {:.0}% of a core", names.join(" and "), used.as_secs_f64() / took * 100.0);
    for ((name, view, screen), (seen, reported)) in views.iter().zip(before) {
        let pictures = screen.since(seen, 1);
        let bytes = host.view(*view).bytes - reported.bytes;
        println!(
            "  {name:7} {:?}: {:4.1} pictures/s, {:5.2} Mbps, delay {}",
            pictures.last().unwrap().size,
            pictures.len() as f64 / took,
            bytes as f64 * 8.0 / took / 1e6,
            spread(delays(&rig.machine, &pictures)),
        );
    }
    rig.end();
}

#[test]
#[ignore = "measures for five minutes, for a release build on a quiet Mac"]
fn measure_each_view_alone_and_both_together() {
    for mode in MODES {
        for (desktop, window) in [(true, false), (false, true), (true, true)] {
            run(mode, desktop, window);
        }
    }
}

#[test]
#[ignore = "measures for a minute, for a release build on a quiet Mac"]
fn measure_how_soon_something_is_seen() {
    for mode in MODES {
        for desktop in [false, true] {
            let rig = Rig::connected(Setup::hardware(mode), desktop);
            let beside = if desktop { "beside Desktop" } else { "alone" };
            let handle = rig.handle(LETTER);
            let mut opening = Vec::new();
            let mut window = None;
            for round in 0..ROUNDS {
                // Not in step with the pictures, and the last one stays open.
                std::thread::sleep(Duration::from_millis(60 + round as u64 * 7 % 17));
                let picked = Instant::now();
                let open = rig.try_open(LETTER, handle).unwrap();
                opening.push(open.screen.first_after(None).at - picked);
                if round + 1 < ROUNDS {
                    open.remote.close();
                    until("it is closed", || rig.link.open_windows() == 0);
                }
                window = Some(open);
            }
            println!("{mode:?}, window {beside}: from the choice to its first picture {}", spread(opening));

            let window = window.unwrap();
            window.remote.set_focused(true);
            window.ready();
            std::thread::sleep(Duration::from_secs(2));
            let mut seen = Vec::new();
            for code in 0..ROUNDS as u16 * 2 {
                std::thread::sleep(Duration::from_millis(40 + u64::from(code) * 7 % 17));
                let pressed = Instant::now();
                let input = window.send(key(code, true)).unwrap();
                // The next picture that is drawn after the key is there shows it.
                let drawn = rig.machine.done.wait("the key arrives", |done| {
                    let it = done.iter().rev().find(|done| done.did == Did::Window(LETTER, input));
                    it.map(|done| done.pictures)
                });
                let shows_it = |picture: &Picture| picture.mark.count > drawn;
                until("it can be seen", || window.screen.latest().as_ref().is_some_and(shows_it));
                let at = window.screen.pictures().iter().find(|picture| shows_it(picture)).unwrap().at;
                seen.push(at - pressed);
            }
            println!("{mode:?}, window {beside}: from a key to a picture after it {}", spread(seen));
            rig.end();
        }
        let rig = Rig::connected(Setup::hardware(mode), false);
        rig.open(LETTER).ready();
        let mut toggled = Vec::new();
        let mut before = None;
        for _ in 0..ROUNDS {
            let asked = Instant::now();
            rig.link.set_desktop(true);
            let picture = rig.desktop.first_after(before);
            toggled.push(picture.at - asked);
            before = picture.key;
            rig.desktop.more(2);
            rig.desktop_off();
        }
        println!("{mode:?}, beside a window: from Desktop on to its first picture {}", spread(toggled));
        rig.end();
    }
}
