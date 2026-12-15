use super::*;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(5);
/// Longer than a watched pasteboard goes without being looked at.
pub const A_WHILE: Duration = Duration::from_millis(1000);

/// A session's clipboard on a pasteboard of its own.
pub struct Private {
    name: String,
    pub shared: Arc<SharedClipboard>,
    /// What the viewer is sent.
    pub sent: Receiver<Message>,
    user: Clipboard<()>,
    told: Receiver<Told>,
}

struct ToViewer(Sender<Message>);

impl Write for ToViewer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.send(Message::decode(&buf[4..]).unwrap());
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn private(coming: Arc<Coming>) -> Private {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let name = format!("dev.macremote.test.{}.{}", std::process::id(), COUNT.fetch_add(1, Relaxed));
    let ((to_viewer, sent), (tell, told)) = (mpsc::channel(), mpsc::channel());
    let user = Clipboard::start_named(name.clone(), |_: &()| true, move |_, what| drop(tell.send(what)));
    let shared = Arc::new(SharedClipboard::on(Some(name.clone()), ToViewer(to_viewer), coming));
    Private { name, shared, sent, user, told }
}

impl Private {
    pub fn user_copies(&self, text: &str) {
        self.user.put(text.into(), ());
        assert!(matches!(self.told.recv_timeout(SOON), Ok(Told::Put(_))));
    }

    pub fn user_sees(&self) -> Told {
        self.user.give(());
        self.told.recv_timeout(SOON).unwrap()
    }

    /// Whether the user sees `text` as soon as the session has got to it.
    pub fn user_gets(&self, text: &str) -> bool {
        let deadline = Instant::now() + SOON;
        while self.user_sees() != Told::Text(text.into()) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Whether the viewer is sent what the user copies. Copies more than
    /// once, as the watching may just be about to begin.
    pub fn is_watched(&self) -> bool {
        (0..5).any(|time| {
            let text = format!("copied {time}");
            self.user_copies(&text);
            self.sent.recv_timeout(A_WHILE) == Ok(Message::Clipboard { text })
        })
    }
}

/// A way to the viewer that says when it is written to, and takes what it is
/// given only when told to.
struct Stuck(Sender<()>, Receiver<()>);

impl Write for Stuck {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.send(()).unwrap();
        self.1.recv().unwrap();
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn what_still_waits_when_the_session_ends_is_never_done() {
    let next = private(Arc::default());
    let ((entered, writing), (go_on, stuck)) = (mpsc::channel(), mpsc::channel());
    let ending = SharedClipboard::on(Some(next.name.clone()), Stuck(entered, stuck), Arc::default());
    next.user_copies("the user's own");
    // The clipboard's thread is held up, as when macOS asks the user, and a
    // text waits behind that when the viewer goes.
    ending.give();
    writing.recv_timeout(SOON).unwrap();
    ending.put("from the last session".into());
    drop(ending);
    go_on.send(()).unwrap();
    assert_eq!(writing.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected), "the thread has ended");
    assert_eq!(next.user_sees(), Told::Text("the user's own".into()));
}

#[test]
fn no_pause_comes_between_letting_a_text_in_and_saying_what_it_belongs_to() {
    let coming = Arc::new(Coming::default());
    let board = private(coming.clone());
    let held_up = coming.hold_up();
    let shared = board.shared.clone();
    let putting = std::thread::spawn(move || shared.put("text".into()));
    let deadline = Instant::now() + SOON;
    // `pause` needs this lock.
    while board.shared.stretch.try_lock().is_ok() {
        assert!(Instant::now() < deadline, "a pause could come in between");
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(held_up);
    putting.join().unwrap();
    assert!(board.user_gets("text"));
}

#[test]
fn a_suspended_clipboard_refuses_what_is_asked_and_goes_on_watching_afterwards() {
    let coming = Arc::new(Coming::default());
    let board = private(coming.clone());
    board.shared.watch(true);
    assert!(board.is_watched());
    let sent = || board.shared.stretch.lock().unwrap().sent;
    board.shared.suspend(true);
    let before = sent();
    board.user_copies("the user's own");
    assert!(board.sent.recv_timeout(A_WHILE).is_err(), "not told of");
    board.shared.give();
    assert_eq!(board.sent.recv_timeout(SOON), Ok(Message::NoClipboard(NoClipboard::Denied)));
    coming.announced();
    board.shared.put("from the viewer".into());
    assert!(coming.wait(SOON, || true));
    assert_eq!(board.user_sees(), Told::Text("the user's own".into()));
    assert_eq!(sent(), before + 1, "the refusal counts as well");

    board.shared.suspend(false);
    assert!(board.sent.recv_timeout(A_WHILE).is_err(), "what was copied meanwhile stays here");
    assert!(board.is_watched());
    board.shared.give();
    assert!(matches!(board.sent.recv_timeout(SOON), Ok(Message::Clipboard { .. })));
}
