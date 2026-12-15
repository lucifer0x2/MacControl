//! Everything at any time: the user, the host's Mac and the connection do what
//! they like, one thing right after the other, and when it is calm again
//! everything has to be as it was wanted last. What was shown on the way is
//! checked by `Rig::end`.

mod calm;
mod step;

use crate::support::{Rig, Setup, Window, LETTER, MODES, PAGE};
use macremote_host::synthetic::DISPLAY;
use macremote_proto::StopReason;
use macremote_viewer::net::{WindowEnd, WindowNews};

/// Numbers that look random and are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (mixed ^ (mixed >> 31)) % limit
    }
}

struct Storm {
    rig: Rig,
    dice: Dice,
    /// What the user wants to see.
    desktop: bool,
    /// How many pictures Desktop had shown when it was switched off, while it is.
    shown_before_off: Option<usize>,
    window: Option<Window>,
    steps: Steps,
}

/// Nothing here closes a window on the host or takes a permission away, so one
/// ends only with the connection or when its captures keep breaking.
fn has_ended(window: &Window) -> bool {
    let news = window.news.with(|news| news.last().cloned());
    let Some(WindowNews::Ended(why)) = news else { return false };
    let expected = [WindowEnd::Closed, WindowEnd::Disconnected, WindowEnd::Stopped(StopReason::CaptureFailed)];
    assert!(expected.contains(&why), "the window has ended: {why:?}");
    true
}

/// Prints what happened if it did not end well.
struct Steps(Vec<String>);

impl Drop for Steps {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("what was done: {:#?}", self.0);
        }
    }
}

fn storm(setup: Setup, seed: u64) {
    let rig = Rig::connected(setup, true);
    for source in [DISPLAY, LETTER, PAGE] {
        rig.machine.mac.with(|world| world.source(source).late = 3);
    }
    let steps = Steps(vec![format!("{:?}, seed {seed}", setup.mode)]);
    let mut storm = Storm { rig, dice: Dice(seed), desktop: true, shown_before_off: None, window: None, steps };
    for _ in 0..60 {
        storm.step();
    }
    storm.calm();
    let Storm { rig, steps: _steps, .. } = storm;
    rig.end();
}

/// The first seed and how many, for long runs: `MACREMOTE_STORMS=1000,50`. A link
/// keeps its threads for as long as the program runs, so not hundreds at once.
fn seeds(usually: u64) -> std::ops::Range<u64> {
    let wanted = std::env::var("MACREMOTE_STORMS").ok();
    let wanted = wanted.as_deref().and_then(|wanted| wanted.split_once(','));
    let (first, count) = wanted.map_or((0, usually), |(first, count)| (first.parse().unwrap(), count.parse().unwrap()));
    first..first + count
}

#[test]
fn whatever_happens_things_are_as_wanted_in_the_end() {
    std::thread::scope(|scope| {
        for mode in MODES {
            scope.spawn(move || seeds(2).for_each(|seed| storm(Setup::fake(mode), seed)));
        }
    });
}

#[test]
#[ignore = "needs a hardware HEVC encoder and decoder"]
fn hw_whatever_happens_things_are_as_wanted_in_the_end() {
    for seed in seeds(4) {
        MODES.into_iter().for_each(|mode| storm(Setup::hardware(mode), seed));
    }
}
