//! Which window is meant: the names the viewer knows windows by, and whether
//! the window behind one is still the same.

use super::process::Started;
use super::server::Shown;
use std::collections::HashMap;

/// What tells a window from every other one, also from one that gets the same
/// numbers later. Never sent to the viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Identity {
    /// The window server's number.
    pub window: u32,
    pub pid: i32,
    pub started: Started,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    There,
    /// The window is closed, off the screen or on another Space, or its app ended.
    Gone,
    /// Something else has its numbers now.
    Replaced,
}

impl Identity {
    /// `window` is what the window server has under the number now, `started`
    /// when the process with the number of the owner started.
    pub fn standing(&self, window: Option<&Shown>, started: Option<Started>) -> Standing {
        match (window, started) {
            (Some(window), _) if window.id != self.window || window.pid != self.pid => Standing::Replaced,
            (_, Some(started)) if started != self.started => Standing::Replaced,
            (Some(_), Some(_)) => Standing::There,
            (None, _) | (_, None) => Standing::Gone,
        }
    }
}

/// The handles given out on one connection. They are random, so that the viewer
/// cannot name a window that it was not offered, and end with the connection.
#[derive(Default)]
pub struct Handles {
    windows: HashMap<u64, Identity>,
}

impl Handles {
    pub fn new() -> Handles {
        Handles::default()
    }

    /// The handle of a window: the one it already has, or a new one.
    pub fn of(&mut self, window: Identity) -> u64 {
        if let Some((handle, _)) = self.windows.iter().find(|(_, known)| **known == window) {
            return *handle;
        }
        loop {
            let handle = random();
            if handle != 0 && !self.windows.contains_key(&handle) {
                self.windows.insert(handle, window);
                return handle;
            }
        }
    }

    /// The window that was offered under `handle`. Whether it is still there is
    /// another question.
    pub fn window(&self, handle: u64) -> Option<Identity> {
        self.windows.get(&handle).copied()
    }

    /// Forgets the windows for which `keep` is false, so that a viewer that
    /// asks for the list all day does not fill the memory.
    pub fn keep(&mut self, keep: impl Fn(&Identity) -> bool) {
        self.windows.retain(|_, window| keep(window));
    }
}

fn random() -> u64 {
    let mut bytes = [0u8; 8];
    // SAFETY: the buffer is as long as the call is told.
    unsafe { libc::arc4random_buf(bytes.as_mut_ptr().cast(), bytes.len()) };
    u64::from_ne_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::super::geometry::Rect;
    use super::*;

    fn identity(window: u32, pid: i32, started: u64) -> Identity {
        Identity { window, pid, started: Started::at(started) }
    }

    fn shown(id: u32, pid: i32) -> Shown {
        Shown { id, pid, layer: 0, bounds: Rect::new(0.0, 0.0, 10.0, 10.0), alpha: 1.0 }
    }

    #[test]
    fn a_window_is_the_same_while_all_three_numbers_are() {
        let window = identity(5, 50, 1000);
        let standing =
            |shown: Option<Shown>, started: Option<u64>| window.standing(shown.as_ref(), started.map(Started::at));
        assert_eq!(standing(Some(shown(5, 50)), Some(1000)), Standing::There);
        assert_eq!(standing(None, Some(1000)), Standing::Gone, "closed");
        assert_eq!(standing(None, None), Standing::Gone, "the app ended");
        assert_eq!(standing(Some(shown(5, 50)), None), Standing::Gone, "the app is just ending");
        assert_eq!(standing(Some(shown(5, 51)), Some(1000)), Standing::Replaced, "of another app");
        assert_eq!(standing(Some(shown(5, 50)), Some(2000)), Standing::Replaced, "the process number was used again");
        assert_eq!(standing(None, Some(2000)), Standing::Replaced);
    }

    #[test]
    fn a_window_keeps_its_handle_and_two_never_share_one() {
        let mut handles = Handles::new();
        let first = handles.of(identity(1, 50, 1000));
        let second = handles.of(identity(2, 50, 1000));
        assert_ne!(first, second);
        assert_eq!(handles.of(identity(1, 50, 1000)), first, "listed again");
        assert_ne!(handles.of(identity(1, 50, 2000)), first, "another process with the same numbers");
        assert_eq!(handles.window(first), Some(identity(1, 50, 1000)));
    }

    #[test]
    fn unknown_and_forgotten_handles_name_nothing() {
        let mut handles = Handles::new();
        let (kept, gone) = (handles.of(identity(1, 50, 1000)), handles.of(identity(2, 50, 1000)));
        handles.keep(|window| window.window == 1);
        assert_eq!(handles.window(gone), None);
        assert!(handles.window(kept).is_some());
        for guess in [0, 1, 2, 50, u64::MAX] {
            assert_eq!(handles.window(guess), None);
        }
        assert_eq!(Handles::new().window(kept), None, "a handle of another connection");
    }
}
