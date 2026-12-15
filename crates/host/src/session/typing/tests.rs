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
