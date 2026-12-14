//! What the viewer's user types and points at, on its way to the thread that
//! does it here: a thread of its own, as a paste may have to wait for its text.

use super::coming::{may_paste, Coming, WAIT_AT_MOST};
use crate::input::Injector;
use macremote_proto::InputEvent;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

/// Whoever carries the events out.
pub trait Hands {
    fn act(&mut self, event: InputEvent);
    /// Lets go of every key and button that is still held.
    fn let_go(&mut self);
}

impl Hands for Injector {
    fn act(&mut self, event: InputEvent) {
        self.handle(event);
    }
    fn let_go(&mut self) {
        self.release_all();
    }
}

enum Typed {
    /// With the stretch between two pauses it belongs to.
    Event(u64, InputEvent),
    /// The sender goes when that has been done, which tells who waits for it.
    LetGo(Sender<()>),
}

/// The reader thread's end. With it goes the thread at the other one.
pub struct Typing {
    typed: Sender<Typed>,
    /// Rises with every pause: events from before one that still wait are dropped.
    stretch: Arc<AtomicU64>,
    coming: Arc<Coming>,
}

impl Typing {
    /// `hands` runs on the new thread, which its result belongs to.
    pub fn start<H: Hands>(
        coming: Arc<Coming>,
        hands: impl FnOnce() -> H + Send + 'static,
    ) -> std::io::Result<(Typing, JoinHandle<()>)> {
        let (typed, events) = mpsc::channel();
        let stretch = Arc::new(AtomicU64::new(0));
        let typing = Typing { typed, stretch: stretch.clone(), coming: coming.clone() };
        let thread = std::thread::Builder::new()
            .name("input".into())
            .spawn(move || act_on(events, &stretch, &coming, hands()))?;
        Ok((typing, thread))
    }

    pub fn event(&self, event: InputEvent) {
        let _ = self.typed.send(Typed::Event(self.stretch.load(SeqCst), event));
    }

    /// Drops what was not done yet and lets go of what is held. Returns once that
    /// is so: an event that is just being carried out is then over too.
    pub fn pause(&self) {
        self.stretch.fetch_add(1, SeqCst);
        // After that, so that a paste this wakes finds itself out of date.
        self.coming.pause();
        let (let_go, done) = mpsc::channel();
        let _ = self.typed.send(Typed::LetGo(let_go));
        // An error as well if that thread is gone, which lets go at its end.
        let _ = done.recv();
    }

    pub fn resume(&self) {
        self.coming.resume();
    }
}

/// Carries the events out, in order, until the reader thread is gone.
fn act_on(events: Receiver<Typed>, stretch: &AtomicU64, coming: &Coming, mut hands: impl Hands) {
    for typed in events {
        match typed {
            Typed::LetGo(done) => {
                hands.let_go();
                drop(done);
            }
            Typed::Event(when, event) => {
                let current = || when == stretch.load(SeqCst);
                if current() && may_paste(&event) && !coming.wait(WAIT_AT_MOST) {
                    break; // it would paste something else
                }
                if current() {
                    hands.act(event);
                }
            }
        }
    }
    hands.let_go();
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use objc2_core_graphics::CGEventFlags;
    use std::sync::Mutex;
    use std::time::Duration;

    pub const SOON: Duration = Duration::from_secs(5);

    struct Recorder(Sender<Option<u16>>);

    impl Hands for Recorder {
        fn act(&mut self, event: InputEvent) {
            let InputEvent::Key { code, .. } = event else { panic!("{event:?}") };
            self.0.send(Some(code)).unwrap();
        }
        fn let_go(&mut self) {
            let _ = self.0.send(None);
        }
    }

    /// With hands that only say what they were told: the key, or `None` for
    /// letting go.
    pub fn start() -> (Typing, Arc<Coming>, Receiver<Option<u16>>) {
        let (done, doing) = mpsc::channel();
        let coming = Arc::new(Coming::default());
        let (typing, _) = Typing::start(coming.clone(), move || Recorder(done)).unwrap();
        (typing, coming, doing)
    }

    pub fn key(code: u16, flags: u32) -> InputEvent {
        InputEvent::Key { code, down: true, flags }
    }

    #[test]
    fn a_pause_lets_go_and_what_follows_it_is_done_again() {
        let (typing, _, doing) = start();
        typing.event(key(1, 0));
        assert_eq!(doing.recv_timeout(SOON), Ok(Some(1)));
        typing.pause();
        assert_eq!(doing.recv_timeout(SOON), Ok(None));
        typing.resume();
        typing.event(key(2, 0));
        assert_eq!(doing.recv_timeout(SOON), Ok(Some(2)));
        drop(typing);
        assert_eq!(doing.recv_timeout(SOON), Ok(None), "also at the end of the session");
    }

    #[test]
    fn input_that_still_waits_at_a_pause_is_never_done() {
        let (typing, coming, doing) = start();
        // A paste that waits for its text, and what was typed after it.
        coming.announced();
        typing.event(key(9, CGEventFlags::MaskCommand.0 as u32));
        typing.event(key(3, 0));
        std::thread::sleep(Duration::from_millis(30));
        typing.pause();
        typing.resume();
        typing.event(key(4, 0));
        assert_eq!(doing.recv_timeout(SOON), Ok(None));
        assert_eq!(doing.recv_timeout(SOON), Ok(Some(4)));
    }

    #[test]
    fn a_pause_returns_only_after_the_last_event_and_letting_go() {
        /// Says when it begins, and takes its time.
        struct Slow(Sender<()>, Arc<Mutex<Vec<&'static str>>>);
        impl Slow {
            fn take_time(&self, what: &'static str) {
                let _ = self.0.send(());
                std::thread::sleep(Duration::from_millis(50));
                self.1.lock().unwrap().push(what);
            }
        }
        impl Hands for Slow {
            fn act(&mut self, _event: InputEvent) {
                self.take_time("event");
            }
            fn let_go(&mut self) {
                self.take_time("let go");
            }
        }
        let ((begun, begins), done) = (mpsc::channel(), Arc::new(Mutex::new(Vec::new())));
        let hands = Slow(begun, done.clone());
        let (typing, _) = Typing::start(Arc::default(), move || hands).unwrap();
        typing.event(key(1, 0));
        begins.recv_timeout(SOON).unwrap();
        typing.pause();
        assert_eq!(*done.lock().unwrap(), ["event", "let go"]);
    }

    #[test]
    fn a_pause_does_not_wait_for_a_thread_that_is_gone() {
        let (typing, coming, doing) = start();
        coming.end();
        typing.event(key(9, CGEventFlags::MaskCommand.0 as u32));
        assert_eq!(doing.recv_timeout(SOON), Ok(None));
        assert!(doing.recv_timeout(SOON).is_err(), "the thread has ended");
        typing.pause();
    }
}
