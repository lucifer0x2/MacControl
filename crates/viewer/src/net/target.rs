//! Which host the reader thread should be connected to. The user interface
//! sets it: no host until the user names one, and none again after
//! Disconnect. Every change has a new generation number, so the reader
//! thread can tell that what it is doing is no longer wanted.

use super::Dial;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Target {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    wanted: Option<Wanted>,
    generation: u64,
}

#[derive(Clone)]
pub struct Wanted {
    pub route: Arc<dyn Dial>,
    pub generation: u64,
    /// Keep trying when the first attempt fails. Without it a failed first
    /// attempt is reported and given up: the address may be wrong.
    pub retry: bool,
}

impl Target {
    /// Connect to `route`, or with `None` to nothing.
    pub fn set(&self, route: Option<Arc<dyn Dial>>, retry: bool) {
        let mut state = self.state.lock().unwrap();
        state.generation += 1;
        let generation = state.generation;
        state.wanted = route.map(|route| Wanted { route, generation, retry });
        self.changed.notify_all();
    }

    /// Blocks until a host is wanted.
    pub fn wait(&self) -> Wanted {
        let state = self.state.lock().unwrap();
        let state = self.changed.wait_while(state, |state| state.wanted.is_none()).unwrap();
        state.wanted.clone().expect("waited for it")
    }

    /// Whether `generation` is still what is wanted, and was not given up.
    pub fn holds(&self, generation: u64) -> bool {
        self.state.lock().unwrap().wanted.as_ref().is_some_and(|wanted| wanted.generation == generation)
    }

    pub fn is_set(&self) -> bool {
        self.state.lock().unwrap().wanted.is_some()
    }

    /// Waits `timeout` unless something else is wanted first. Returns whether it
    /// waited to the end.
    pub fn pause(&self, generation: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.state.lock().unwrap();
        while state.generation == generation {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return true;
            }
            state = self.changed.wait_timeout(state, left).unwrap().0;
        }
        false
    }

    /// Gives `generation` up, unless something else is wanted by now.
    pub fn give_up(&self, generation: u64) {
        let mut state = self.state.lock().unwrap();
        if state.generation == generation {
            state.wanted = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Route;
    use super::*;

    fn route(peer: &str) -> Arc<dyn Dial> {
        Arc::new(Route { peer: peer.into(), remote_command: "x".into(), options: Default::default() })
    }

    #[test]
    fn the_reader_waits_for_a_host_and_notices_a_change() {
        let target = Arc::new(Target::default());
        let waiting = target.clone();
        let reader = std::thread::spawn(move || waiting.wait());
        std::thread::sleep(Duration::from_millis(20));
        target.set(Some(route("a@b")), false);
        let wanted = reader.join().unwrap();
        assert_eq!((wanted.route.host(), wanted.retry), ("a@b", false));
        assert!(target.holds(wanted.generation));

        // Disconnect cuts a pause short.
        let pausing = target.clone();
        let generation = wanted.generation;
        let reader = std::thread::spawn(move || pausing.pause(generation, Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(20));
        target.set(None, false);
        assert!(!reader.join().unwrap());
        assert!(!target.holds(generation));
    }

    #[test]
    fn giving_up_leaves_a_newer_wish_alone() {
        let target = Target::default();
        target.set(Some(route("old")), false);
        let old = target.wait();
        target.set(Some(route("new")), false);
        target.give_up(old.generation);
        assert!(target.is_set());
        assert_eq!(target.wait().route.host(), "new");
        let new = target.wait();
        target.give_up(new.generation);
        assert!(target.pause(new.generation, Duration::from_millis(1)), "nothing changed the generation");
        assert!(target.state.lock().unwrap().wanted.is_none());
    }

    #[test]
    fn what_was_given_up_is_not_tried_again() {
        let target = Target::default();
        target.set(Some(route("a@b")), false);
        let generation = target.wait().generation;
        target.give_up(generation);
        assert!(!target.holds(generation) && !target.is_set());
    }
}
