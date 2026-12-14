//! Ending the session cleanly when the host is stopped: `macremote-host off`
//! (launchd sends SIGTERM) or Ctrl-C in a terminal. The viewer is told at
//! once, instead of looking at a still picture until its idle timeout.

use crate::log;
use macremote_transport::Handle;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Long enough for the closing packet to leave.
const CLOSE_GRACE: Duration = Duration::from_millis(200);

/// The connection of the session in progress, if any.
#[derive(Clone, Default)]
pub struct Current(Arc<Mutex<Option<Handle>>>);

impl Current {
    pub fn set(&self, handle: Option<Handle>) {
        *self.0.lock().unwrap() = handle;
    }
}

/// Call before any other thread starts: the signals are blocked in every
/// thread and taken by one that waits for them.
pub fn close_on_stop(current: Current) {
    // SAFETY: plain signal-set operations on a set this function owns.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: `set` and `signal` outlive the call.
        unsafe { libc::sigwait(&set, &mut signal) };
        let handle = current.0.lock().unwrap().take();
        log::info(&format!(
            "stopping on signal {signal}{}",
            if handle.is_some() { ", ending the session" } else { "" }
        ));
        if let Some(handle) = handle {
            handle.close();
            std::thread::sleep(CLOSE_GRACE);
        }
        std::process::exit(0);
    });
}
