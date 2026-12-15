//! The process of a program that was started, which need not be a child of this
//! one: macOS starts an app for us.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub(crate) struct Process {
    pid: i32,
    end: Arc<End>,
}

/// Set once and for good. macOS reports the end a single time, and may then give
/// the process ID to somebody else.
#[derive(Default)]
struct End {
    came: Mutex<bool>,
    changed: Condvar,
}

impl Process {
    /// Call it soon after the start, for the same reason.
    pub fn new(pid: i32) -> Process {
        let end = Arc::new(End::default());
        match watch(pid) {
            Ok(queue) => {
                let end = end.clone();
                std::thread::spawn(move || {
                    wait_for_exit(&queue, pid);
                    end.set();
                });
            }
            Err(_) => end.set(),
        }
        Process { pid, end }
    }

    /// Waits for it to end by itself, so long and no longer.
    pub fn ends_within(&self, within: Duration) -> bool {
        let came = self.end.came.lock().unwrap();
        *self.end.changed.wait_timeout_while(came, within, |came| !*came).unwrap().0
    }

    /// Ends it whatever it does, unless it has ended.
    pub fn end(&self) {
        let came = self.end.came.lock().unwrap();
        if !*came {
            // SAFETY: only sends a signal. The process has not ended, as far as
            // anybody here knows, so the ID is still its own.
            unsafe { libc::kill(self.pid, libc::SIGKILL) };
        }
    }
}

impl End {
    fn set(&self) {
        *self.came.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

/// Waits for all of them together, so long and no longer, and ends the others.
pub(crate) fn end_all(processes: &[Arc<Process>], within: Duration) {
    let deadline = Instant::now() + within;
    for process in processes {
        if !process.ends_within(deadline.saturating_duration_since(Instant::now())) {
            process.end();
        }
    }
}

fn watch(pid: i32) -> io::Result<OwnedFd> {
    // SAFETY: the queue is new and nobody else's; it gets one valid change.
    unsafe {
        let queue = libc::kqueue();
        if queue < 0 {
            return Err(io::Error::last_os_error());
        }
        let queue = OwnedFd::from_raw_fd(queue);
        match libc::kevent(queue.as_raw_fd(), &exit_of(pid, libc::EV_ADD), 1, null_mut(), 0, null()) {
            0 => Ok(queue),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

fn wait_for_exit(queue: &OwnedFd, pid: i32) {
    let mut event = exit_of(pid, 0);
    // SAFETY: a valid queue, no changes and room for one event. A signal to this
    // thread ends the wait early, which is no exit.
    while unsafe { libc::kevent(queue.as_raw_fd(), null(), 0, &mut event, 1, null()) } < 0
        && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
    {}
}

fn exit_of(pid: i32, flags: u16) -> libc::kevent {
    let filter = libc::EVFILT_PROC;
    libc::kevent { ident: pid as usize, filter, flags, fflags: libc::NOTE_EXIT, data: 0, udata: null_mut() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    const LONG: Duration = Duration::from_secs(20);

    /// Ends once its input does.
    fn patient() -> (Child, Arc<Process>) {
        let child = Command::new("/bin/sh").args(["-c", "read line"]).stdin(Stdio::piped()).spawn().unwrap();
        let process = Arc::new(Process::new(child.id() as i32));
        (child, process)
    }

    #[test]
    fn the_end_of_a_process_is_noticed_and_remembered() {
        let (mut child, process) = patient();
        assert!(!process.ends_within(Duration::from_millis(1)), "it waits for a line");
        drop(child.stdin.take());
        assert!(process.ends_within(LONG) && process.ends_within(Duration::ZERO));
        assert!(child.wait().unwrap().code().is_some(), "nobody killed it");
        // With its ID somebody else's, this would end a stranger.
        process.end();
        assert!(Process::new(child.id() as i32).ends_within(LONG), "there is no such process any more");
    }

    #[test]
    fn everybody_who_waits_hears_of_it() {
        let (mut child, process) = patient();
        let waiting = [(); 3].map(|()| {
            let process = process.clone();
            std::thread::spawn(move || process.ends_within(LONG))
        });
        drop(child.stdin.take());
        assert_eq!(waiting.map(|thread| thread.join().unwrap()), [true; 3]);
        child.wait().unwrap();
    }

    #[test]
    fn those_that_do_not_end_in_time_are_ended_after_one_wait_for_all() {
        let (frozen, processes): (Vec<_>, Vec<_>) = (0..4).map(|_| patient()).unzip();
        let (began, wait) = (Instant::now(), Duration::from_millis(100));
        end_all(&processes, wait);
        assert!(began.elapsed() < 3 * wait, "{:?}", began.elapsed());
        for mut child in frozen {
            assert_eq!(child.wait().unwrap().code(), None, "a signal ended it");
        }
    }
}
