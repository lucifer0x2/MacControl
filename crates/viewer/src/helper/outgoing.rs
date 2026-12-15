//! What one side has to say and has not written yet. Whoever says it never
//! waits: a thread of its own writes to the socket, which the other side may be
//! slow to read.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// The other side does not read if so many messages wait. No more than one of
/// them is ever a frame, so they are small.
const MOST: usize = 1024;

#[derive(Default)]
pub(crate) struct Outgoing {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Vec<u8>>,
    writing: bool,
    ended: bool,
}

impl Outgoing {
    /// Returns whether there was room. Nothing is taken any more after `end`.
    pub fn push(&self, message: Vec<u8>) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.waiting.len() >= MOST {
            return false;
        }
        if !state.ended {
            state.waiting.push_back(message);
            self.changed.notify_all();
        }
        true
    }

    /// Nothing more is written but what is being written.
    pub fn end(&self) {
        let mut state = self.state.lock().unwrap();
        state.ended = true;
        state.waiting.clear();
        self.changed.notify_all();
    }

    /// Waits until everything is written, but not for longer than this.
    pub fn flush(&self, within: Duration) {
        let state = self.state.lock().unwrap();
        let busy = |state: &mut State| !state.ended && (state.writing || !state.waiting.is_empty());
        drop(self.changed.wait_timeout_while(state, within, busy).unwrap());
    }

    /// For tests: what waits, for which there is no writer then.
    pub fn take(&self) -> Vec<Vec<u8>> {
        self.state.lock().unwrap().waiting.drain(..).collect()
    }

    /// The writer thread's work, until `end` or until writing fails.
    pub fn write_to(&self, stream: &mut impl Write) -> io::Result<()> {
        loop {
            let mut state = self.state.lock().unwrap();
            state.writing = false;
            self.changed.notify_all();
            let mut state = self.changed.wait_while(state, |state| state.waiting.is_empty() && !state.ended).unwrap();
            let Some(message) = state.waiting.pop_front() else { return Ok(()) };
            state.writing = true;
            drop(state);
            if let Err(error) = stream.write_all(&message) {
                self.end();
                return Err(error);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::Arc;

    const SOON: Duration = Duration::from_secs(10);

    #[test]
    fn messages_are_written_in_order_and_flush_waits_for_them() {
        let (out, (mut ours, mut theirs)) = (Arc::new(Outgoing::default()), UnixStream::pair().unwrap());
        assert!(out.push(vec![1, 2]) && out.push(vec![3]), "also before there is a writer");
        let writer = out.clone();
        let thread = std::thread::spawn(move || writer.write_to(&mut ours));
        out.flush(SOON);
        let mut read = [0; 3];
        theirs.read_exact(&mut read).unwrap();
        assert_eq!(read, [1, 2, 3]);
        out.end();
        assert!(thread.join().unwrap().is_ok());
        assert!(out.push(vec![4]), "what is said after the end is nobody's trouble");
        out.flush(SOON);
    }

    /// Says when it is given something and is not done before the sender is gone.
    struct Stuck {
        given: Sender<()>,
        done: Receiver<()>,
    }

    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.given.send(()).unwrap();
            let _ = self.done.recv();
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_side_that_does_not_read_makes_it_full_and_holds_nobody_up() {
        let (out, (given, writing), (release, done)) = (Arc::new(Outgoing::default()), channel(), channel());
        let writer = out.clone();
        let thread = std::thread::spawn(move || writer.write_to(&mut Stuck { given, done }));
        assert!(out.push(vec![0]));
        writing.recv().unwrap();
        assert!((0..MOST).all(|_| out.push(vec![0])));
        assert!(!out.push(vec![0]));
        out.flush(Duration::ZERO);
        out.end();
        drop(release);
        assert!(thread.join().unwrap().is_err(), "the write that was held up fails with the socket");
    }
}
