//! Posts real events through the hands of a session into the test app and looks
//! at where they arrive, while another of its windows keeps taking the focus.
//! Part of `window-check`, see `window::check`; never part of a session.
//!
//! It is careful, as a mistake here would type into somebody's window: nothing
//! starts on a locked screen or without the permission, only a key that means
//! nothing is typed, every event is looked for before the next one, and the
//! first that is not where it should be ends it.

use super::tally::{Arrival, Sent, Tally};
use super::*;
use crate::input::fingers::Act;
use crate::window::aim::Target;
use crate::window::Point;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// F20: no keyboard has it and no app listens to it.
const KEY: u16 = 90;
const ROUNDS: u32 = 300;
const LOOK: Duration = Duration::from_micros(200);

/// Posts events with a number written on them.
pub trait PostNumbered {
    fn post_numbered(&self, act: &Act, number: i64);
    fn pointer(&self) -> Point;
}

impl PostNumbered for Hid {
    fn post_numbered(&self, act: &Act, number: i64) {
        Hid::post_numbered(self, act, number);
    }
    fn pointer(&self) -> Point {
        Post::pointer(self)
    }
}

/// Stands between the hands and what posts: they call it right after the check.
struct Numbering<N> {
    post: N,
    last: i64,
    sent: Rc<RefCell<Vec<Sent>>>,
}

impl<N: PostNumbered> Post for Numbering<N> {
    fn post(&mut self, act: &Act) {
        let checked = uptime();
        self.last += 1;
        self.post.post_numbered(act, self.last);
        self.sent.borrow_mut().push(Sent { number: self.last, checked, lets_go: act.lets_go() });
    }
    fn pointer(&self) -> Point {
        self.post.pointer()
    }
}

/// Where the test apps write what they get; the target's is one of them.
pub trait Logs {
    /// Everything that came since the last time.
    fn read(&mut self) -> Vec<Arrival>;
}

pub struct LogFiles(Vec<(BufReader<File>, String)>);

impl LogFiles {
    pub fn open(paths: &[String]) -> Result<LogFiles, String> {
        let open = |path: &String| {
            let file = File::open(Path::new(path)).map_err(|error| format!("{path}: {error}"))?;
            Ok((BufReader::new(file), String::new()))
        };
        paths.iter().map(open).collect::<Result<_, String>>().map(LogFiles)
    }
}

impl Logs for LogFiles {
    fn read(&mut self) -> Vec<Arrival> {
        let mut arrivals = Vec::new();
        for (file, line) in &mut self.0 {
            // The last line may be there in part only; the rest comes later.
            while file.read_line(line).is_ok_and(|length| length > 0) && line.ends_with('\n') {
                arrivals.extend(Arrival::read(line));
                line.clear();
            }
        }
        arrivals
    }
}

/// The real thing, for `window::check`.
pub fn run(target: Target, logs: &[String]) -> Result<(), String> {
    if crate::lock::is_locked() {
        return Err("the screen is locked: nothing is posted".into());
    }
    if !crate::window::accessibility_granted() || !crate::input::access_granted(false) {
        return Err("this needs the Accessibility permission".into());
    }
    let logs = LogFiles::open(logs)?;
    let mut trial = Trial::new(target, Mac::new(), Hid::new(), logs, Duration::from_millis(500));
    let outcome = trial.run(ROUNDS);
    println!("{}", trial.tally.report());
    outcome
}

struct Trial<D, N, L> {
    hands: OneWindow<D, Numbering<N>>,
    target: Target,
    sent: Rc<RefCell<Vec<Sent>>>,
    logs: L,
    /// Those that came before they were looked for.
    arrived: HashMap<i64, Arrival>,
    /// How long an event may take.
    patience: Duration,
    tally: Tally,
}

impl<D: Desktop, N: PostNumbered, L: Logs> Trial<D, N, L> {
    fn new(target: Target, desktop: D, post: N, logs: L, patience: Duration) -> Self {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let geometry = Arc::new(CurrentGeometry::default());
        let Size { width, height } = target.size;
        if let Some(points) = macremote_proto::Size::new(width.round() as u32, height.round() as u32) {
            geometry.set(Geometry { number: target.geometry, points });
        }
        let post = Numbering { post, last: 0, sent: sent.clone() };
        let hands = OneWindow::new(target.identity, geometry, Box::new(|_| {}), desktop, post);
        Trial { hands, target, sent, logs, arrived: HashMap::new(), patience, tally: Tally::default() }
    }

    fn run(&mut self, rounds: u32) -> Result<(), String> {
        let outcome = (0..rounds).try_for_each(|round| self.round(round));
        // Only what is held is posted here.
        self.hands.let_go();
        outcome
    }

    /// A key, a move, a click and a scroll, in another place each time, away
    /// from the edges and the title bar.
    fn round(&mut self, round: u32) -> Result<(), String> {
        let x = 0.3 + (round * 7 % 40) as f32 / 100.0;
        let y = 0.4 + (round * 11 % 40) as f32 / 100.0;
        if round.is_multiple_of(5) {
            self.hands.focus_gained();
        }
        let left = macremote_proto::buttons::LEFT;
        let key = |down| WindowEvent::Key { code: KEY, down, flags: 0 };
        let pointer = |buttons, clicks| WindowEvent::Pointer { x, y, buttons, clicks };
        let scroll = WindowEvent::Scroll { x, y, dx: 0.0, dy: 1.0, precise: true, phase: ScrollPhase::None };
        for event in [key(true), key(false), pointer(0, 0), pointer(left, 1), pointer(0, 1), scroll] {
            self.post(event)?;
        }
        Ok(())
    }

    fn post(&mut self, event: WindowEvent) -> Result<(), String> {
        self.hands.act(WindowInput { geometry: self.target.geometry, event });
        let sent = std::mem::take(&mut *self.sent.borrow_mut());
        let releases =
            matches!(event, WindowEvent::Key { down: false, .. } | WindowEvent::Pointer { clicks: 1, buttons: 0, .. });
        if sent.is_empty() && !releases {
            self.tally.refused += 1;
        }
        for sent in sent {
            let arrival = self.wait_for(sent.number);
            self.tally.count(&sent, arrival, self.target.identity.window)?;
        }
        Ok(())
    }

    fn wait_for(&mut self, number: i64) -> Option<Arrival> {
        let deadline = Instant::now() + self.patience;
        loop {
            self.arrived.extend(self.logs.read().into_iter().map(|arrival| (arrival.number, arrival)));
            let arrival = self.arrived.remove(&number);
            if arrival.is_some() || Instant::now() >= deadline {
                return arrival;
            }
            std::thread::sleep(LOOK);
        }
    }
}

/// The clock that all processes share, in nanoseconds.
fn uptime() -> u64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `time` outlives the call.
    unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut time) };
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::fake::{identity, Fake, World, CHAT, DRAFT, EDITOR, LETTER, SPOT};
    use std::io::Write;

    /// Where an event ends up, given the windows at that moment.
    struct FakePost {
        world: Rc<RefCell<World>>,
        log: Rc<RefCell<Vec<Arrival>>>,
        /// Done after so many events, between the check and the delivery.
        theft: (i64, fn(&mut World)),
    }

    impl PostNumbered for FakePost {
        fn post_numbered(&self, act: &Act, number: i64) {
            let mut world = self.world.borrow_mut();
            if number == self.theft.0 {
                self.theft.1(&mut world);
            }
            let window = match *act {
                Act::Key { .. } => world.typed(),
                Act::Move { at, .. } | Act::Button { at, .. } | Act::Scroll { at: Some(at), .. } => world.clicked(at),
                Act::Scroll { .. } => None,
            };
            // Another app's window says nothing.
            let ours = |id: &u32| world.windows.iter().any(|shown| shown.id == *id && shown.pid == EDITOR);
            self.log.borrow_mut().extend(window.filter(ours).map(|window| Arrival { window, number, at: uptime() }));
        }
        fn pointer(&self) -> Point {
            Point { x: 0.0, y: 0.0 }
        }
    }

    struct FakeLog(Rc<RefCell<Vec<Arrival>>>);

    impl Logs for FakeLog {
        fn read(&mut self) -> Vec<Arrival> {
            std::mem::take(&mut self.0.borrow_mut())
        }
    }

    fn trial(theft: (i64, fn(&mut World))) -> Trial<Fake, FakePost, FakeLog> {
        let (fake, log) = (Fake::new(World::new()), Rc::new(RefCell::new(Vec::new())));
        let post = FakePost { world: fake.world.clone(), log: log.clone(), theft };
        let target = Target { identity: identity(LETTER), geometry: 0, size: SPOT.size() };
        Trial::new(target, fake, post, FakeLog(log), Duration::from_millis(5))
    }

    #[test]
    fn with_nobody_in_the_way_everything_arrives() {
        let mut trial = trial((0, |_| {}));
        assert_eq!(trial.run(20), Ok(()));
        let Tally { sent, by_the_target, refused, .. } = trial.tally;
        assert_eq!((sent, by_the_target, refused), (20 * 7, 20 * 7, 0), "a scroll is a move and a scroll");
    }

    #[test]
    fn a_focus_that_goes_before_the_check_costs_refusals_and_nothing_else() {
        let mut trial = trial((0, |_| {}));
        for round in 0..20 {
            trial.hands.desktop.change(|world| world.raise(DRAFT));
            assert_eq!(trial.round(round), Ok(()));
        }
        // The key and the move, until the click brings the window back; in every
        // fifth round it comes to the front before.
        let Tally { sent, by_the_target, refused, .. } = trial.tally;
        assert_eq!((sent, by_the_target, refused), (4 * 7 + 16 * 4, 4 * 7 + 16 * 4, 16 * 2));
    }

    #[test]
    fn the_first_event_that_goes_astray_ends_it() {
        let mut astray = trial((8, |world| world.raise(DRAFT)));
        let error = astray.run(20).unwrap_err();
        assert_eq!(error, format!("event 8 reached window {DRAFT} and not {LETTER}"));
        assert_eq!((astray.tally.sent, astray.tally.by_another_window), (8, 1));
        // To a window that does not say so.
        let mut lost = trial((8, |world| world.raise(CHAT)));
        assert!(lost.run(20).unwrap_err().contains("did not arrive"));
        assert_eq!(lost.tally.sent, 8);
    }

    #[test]
    fn a_line_that_is_not_complete_yet_is_read_when_it_is() {
        let path = std::env::temp_dir().join(format!("mr-arrivals-{}", std::process::id()));
        let mut file = File::create(&path).unwrap();
        let mut logs = LogFiles::open(&[path.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(logs.read(), []);
        write!(file, "pid 5 windows 1 2\narrived 1 move 3 100\narrived 1 key-d").unwrap();
        assert_eq!(logs.read(), [Arrival { window: 1, number: 3, at: 100 }]);
        writeln!(file, "own 4 200").unwrap();
        assert_eq!(logs.read(), [Arrival { window: 1, number: 4, at: 200 }]);
        std::fs::remove_file(&path).unwrap();
        assert!(LogFiles::open(&["/nowhere/at/all".into()]).is_err());
    }
}
