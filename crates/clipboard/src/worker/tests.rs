use super::*;
use crate::board::tests::{mark_concealed, private};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;

const SOON: Duration = Duration::from_secs(5);
const A_WHILE: Duration = Duration::from_millis(1000);

/// Moves a board to the thread that will own it.
struct Moved(Board);
// SAFETY: the test hands it over and does not keep it.
unsafe impl Send for Moved {}

type Started = (Clipboard<&'static str>, Board, Receiver<(&'static str, Told)>);

fn start() -> Started {
    start_with(|_| true, |_| ())
}

/// `telling` runs before something told is passed on.
fn start_with(
    holds: impl Fn(&&'static str) -> bool + Send + 'static,
    telling: impl Fn(&'static str) + Send + 'static,
) -> Started {
    let (ours, user) = private();
    let ours = Moved(ours);
    let (sender, told) = mpsc::channel();
    let open = move || {
        let whole = ours;
        whole.0
    };
    let tell = move |whose: &&'static str, what| {
        telling(whose);
        drop(sender.send((*whose, what)));
    };
    (Clipboard::on(open, holds, tell), user, told)
}

#[test]
fn it_gives_and_takes_text_when_asked() {
    let (clipboard, mut user, told) = start();
    clipboard.give("first");
    assert_eq!(told.recv_timeout(SOON), Ok(("first", Told::Nothing)));
    user.write("copied here");
    assert!(told.recv_timeout(A_WHILE).is_err(), "nobody asked");
    clipboard.give("second");
    assert_eq!(told.recv_timeout(SOON), Ok(("second", Told::Text("copied here".into()))));
    clipboard.put("từ xa".into(), "third");
    assert_eq!(told.recv_timeout(SOON), Ok(("third", Told::Put(5))));
    assert_eq!(user.read(), Held::Text("từ xa".into()));
}

#[test]
fn watching_tells_new_copies_but_neither_old_ones_nor_its_own_nor_passwords() {
    let (clipboard, mut user, told) = start();
    user.write("before");
    clipboard.watch(Some("watcher"));
    assert!(told.recv_timeout(A_WHILE).is_err(), "what was there already");
    user.write("after");
    assert_eq!(told.recv_timeout(SOON), Ok(("watcher", Told::Text("after".into()))));
    clipboard.put("from the other side".into(), "other");
    assert_eq!(told.recv_timeout(SOON), Ok(("other", Told::Put(19))));
    assert!(told.recv_timeout(A_WHILE).is_err(), "an echo");
    user.write("hunter2");
    mark_concealed(&user);
    assert!(told.recv_timeout(A_WHILE).is_err(), "a password");
    clipboard.watch(None);
    user.write("later");
    assert!(told.recv_timeout(A_WHILE).is_err(), "no longer watching");
}

#[test]
fn what_no_longer_holds_when_its_turn_comes_is_not_done() {
    let gone = Arc::new(AtomicBool::new(false));
    let (release, released) = mpsc::channel::<()>();
    let holds = {
        let gone = gone.clone();
        move |whose: &&str| *whose != "first host" || !gone.load(SeqCst)
    };
    // Stands for a read that waits for the user.
    let telling = move |whose: &str| {
        if whose == "slow" {
            released.recv().unwrap();
        }
    };
    let (clipboard, mut user, told) = start_with(holds, telling);
    user.write("the user's own");
    clipboard.give("slow");
    clipboard.put("from the first host".into(), "first host");
    clipboard.give("first host");
    clipboard.give("second host");
    gone.store(true, SeqCst);
    release.send(()).unwrap();
    let own = || Told::Text("the user's own".into());
    assert_eq!(told.recv_timeout(SOON), Ok(("slow", own())));
    assert_eq!(told.recv_timeout(SOON), Ok(("second host", own())), "nothing was replaced or told in between");
}

#[test]
fn what_no_longer_holds_after_the_read_is_not_told() {
    // Holds before the read and not after it, as when the user switches
    // automatic sending off while macOS asks them about the read.
    let looks = AtomicUsize::new(0);
    let holds = move |whose: &&str| *whose != "changed their mind" || looks.fetch_add(1, SeqCst) == 0;
    let (clipboard, mut user, told) = start_with(holds, |_| ());
    user.write("copied");
    clipboard.give("changed their mind");
    clipboard.give("next");
    assert_eq!(told.recv_timeout(SOON), Ok(("next", Told::Text("copied".into()))));
}

#[test]
fn the_thread_ends_with_its_handle() {
    let (clipboard, _user, told) = start();
    clipboard.watch(Some("watcher"));
    drop(clipboard);
    assert_eq!(told.recv_timeout(SOON), Err(RecvTimeoutError::Disconnected));
}
