//! Carries out what the viewer wants the window's size to be. An app may take a
//! while, or animate it, so it is answered when the size no longer changes.

use crate::window::aim::{self, Target};
use crate::window::{Desktop, Identity, Refusal, Size};
use std::time::Duration;

/// How long the size has to stay the same.
const STILL: Duration = Duration::from_millis(100);
/// Answered after this in any case.
const LONGEST: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Resizing {
    running: Option<Running>,
    /// Came meanwhile. Only the newest counts, and it answers for those before.
    next: Option<(u32, Size)>,
}

struct Running {
    request: u32,
    began: Duration,
    size: Size,
    /// Since when it has that size.
    since: Duration,
}

impl Resizing {
    /// Returns the request that is done with, here and in `look`. Whatever
    /// became of it, the window's size says it.
    pub fn ask(&mut self, request: u32, to: Size, window: &Identity, desktop: &impl Desktop) -> Option<u32> {
        self.next = Some((request, to));
        if self.running.is_some() {
            return None;
        }
        self.start(window, desktop)
    }

    pub fn look(&mut self, window: &Identity, desktop: &impl Desktop) -> Option<u32> {
        let Some(running) = self.running.as_mut() else { return self.start(window, desktop) };
        let now = desktop.now();
        if let Ok(Target { size, .. }) = Target::of(*window, 0, desktop) {
            if !size.is_about(running.size) {
                (running.size, running.since) = (size, now);
            }
            if now < running.since + STILL && now < running.began + LONGEST {
                return None;
            }
        }
        let done = running.request;
        self.running = None;
        if self.next.is_some() {
            return self.start(window, desktop);
        }
        Some(done)
    }

    fn start(&mut self, window: &Identity, desktop: &impl Desktop) -> Option<u32> {
        let (request, to) = self.next.take()?;
        match aim::resize(window, to, desktop) {
            Ok(size) => {
                let now = desktop.now();
                self.running = Some(Running { request, began: now, size, since: now });
                None
            }
            // The input thread had to see to something else. At the next look.
            Err(Refusal::Unwanted) => {
                self.next = Some((request, to));
                None
            }
            Err(_) => Some(request),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::fake::{identity, Fake, World, LETTER, SPOT};

    fn size(width: f64, height: f64) -> Size {
        Size { width, height }
    }

    fn now(fake: &Fake) -> Size {
        fake.world.borrow_mut().window(LETTER).bounds.size()
    }

    /// Looks every 60 ms. Returns the answer and how many looks it took.
    fn answer(resizing: &mut Resizing, fake: &Fake) -> (u32, u32) {
        for look in 1..100 {
            fake.pass(Duration::from_millis(60));
            if let Some(request) = resizing.look(&identity(LETTER), fake) {
                return (request, look);
            }
        }
        panic!("never answered");
    }

    #[test]
    fn a_size_is_answered_once_the_window_has_it() {
        let (fake, mut resizing) = (Fake::new(World::new()), Resizing::default());
        assert_eq!(resizing.look(&identity(LETTER), &fake), None, "nothing was asked");
        assert_eq!(resizing.ask(7, size(640.0, 480.0), &identity(LETTER), &fake), None);
        assert_eq!(answer(&mut resizing, &fake), (7, 2));
        assert_eq!(now(&fake), size(640.0, 480.0));
        assert_eq!(resizing.look(&identity(LETTER), &fake), None, "answered once");
    }

    #[test]
    fn an_app_that_takes_its_time_is_waited_for_but_not_for_ever() {
        let (fake, mut resizing) = (Fake::new(World::new()), Resizing::default());
        fake.change(|world| world.growing = (1..=4).map(|step| size(400.0 + 60.0 * step as f64, 300.0)).collect());
        // The first of these is there when it is looked whether the window is.
        resizing.ask(1, size(640.0, 300.0), &identity(LETTER), &fake);
        assert_eq!(answer(&mut resizing, &fake), (1, 5));
        assert_eq!(now(&fake), size(640.0, 300.0));
        fake.change(|world| world.growing = (0..500).map(|step| size(400.0 + step as f64 * 2.0, 300.0)).collect());
        resizing.ask(2, size(500.0, 300.0), &identity(LETTER), &fake);
        assert_eq!(answer(&mut resizing, &fake), (2, 17), "after a second");
    }

    #[test]
    fn only_the_newest_is_carried_out_and_it_answers_for_the_others() {
        let (fake, mut resizing) = (Fake::new(World::new()), Resizing::default());
        for request in 1..=9 {
            let to = size(400.0 + f64::from(request), 300.0);
            assert_eq!(resizing.ask(request, to, &identity(LETTER), &fake), None);
        }
        assert_eq!(now(&fake), size(401.0, 300.0), "the first is under way");
        assert_eq!(answer(&mut resizing, &fake).0, 9);
        assert_eq!(now(&fake), size(409.0, 300.0));
    }

    #[test]
    fn what_the_app_makes_of_it_counts_and_a_refusal_is_answered_at_once() {
        let least = |to: Size| size(to.width.max(350.0), to.height.max(250.0));
        let (fake, mut resizing) = (Fake::new(World { resized: least, ..World::new() }), Resizing::default());
        resizing.ask(1, size(10.0, 10.0), &identity(LETTER), &fake);
        assert_eq!(answer(&mut resizing, &fake).0, 1);
        assert_eq!(now(&fake), size(350.0, 250.0));
        let fixed = Fake::new(World { resized: |_| SPOT.size(), ..World::new() });
        resizing.ask(2, size(900.0, 500.0), &identity(LETTER), &fixed);
        assert_eq!(answer(&mut resizing, &fixed).0, 2);
        assert_eq!(now(&fixed), SPOT.size());
        for change in
            [|world: &mut World| world.dialog = true, World::open_menu, |world: &mut World| world.locked = true]
        {
            let fake = Fake::new(World::new());
            fake.change(change);
            assert_eq!(resizing.ask(3, size(900.0, 500.0), &identity(LETTER), &fake), Some(3));
            assert_eq!(now(&fake), SPOT.size());
        }
    }

    #[test]
    fn a_window_that_closes_meanwhile_is_answered_too() {
        let (fake, mut resizing) = (Fake::new(World::new()), Resizing::default());
        resizing.ask(1, size(640.0, 480.0), &identity(LETTER), &fake);
        fake.change(|world| world.close(LETTER));
        assert_eq!(answer(&mut resizing, &fake), (1, 1));
    }
}
