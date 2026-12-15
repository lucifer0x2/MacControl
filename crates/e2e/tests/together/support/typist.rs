//! A user who does not stop typing and pointing in a window, and what is down
//! on the host's Mac after it.

use super::window::{key, pointer, Window};
use macremote_host::synthetic::Did;
use macremote_proto::buttons::LEFT;
use macremote_proto::{InputEvent, WindowEvent, WindowInput};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::thread::{Scope, ScopedJoinHandle};
use std::time::Duration;

const BETWEEN_EVENTS: Duration = Duration::from_millis(2);

/// Tells the threads of a test that it is over.
#[derive(Default)]
pub struct Stop(AtomicBool);

/// Sets it at the latest when it goes.
pub struct StopAtLast<'a>(&'a Stop);

impl Stop {
    pub fn set(&self) {
        self.0.store(true, SeqCst);
    }
    pub fn is_set(&self) -> bool {
        self.0.load(SeqCst)
    }
    /// For the thread of the test: otherwise the others would go on for ever
    /// after it has failed.
    pub fn at_last(&self) -> StopAtLast<'_> {
        StopAtLast(self)
    }
}

impl Drop for StopAtLast<'_> {
    fn drop(&mut self) {
        self.0.set();
    }
}

pub struct Typist<'scope> {
    thread: ScopedJoinHandle<'scope, Vec<WindowInput>>,
}

impl<'scope> Typist<'scope> {
    /// Goes on until `stop`, and to the end of what it is at then: no key or
    /// button stays down.
    pub fn start<'env>(
        scope: &'scope Scope<'scope, 'env>,
        window: &'scope Window,
        stop: &'scope Stop,
    ) -> Typist<'scope> {
        let thread = scope.spawn(move || {
            let mut sent = Vec::new();
            for round in 0.. {
                for event in strokes(round) {
                    sent.extend(window.send(event));
                    std::thread::sleep(BETWEEN_EVENTS);
                }
                if stop.is_set() {
                    break;
                }
            }
            sent
        });
        Typist { thread }
    }

    /// What was sent, in order. Set the flag first.
    pub fn sent(self) -> Vec<WindowInput> {
        self.thread.join().expect("the typist did not panic")
    }
}

/// Every position is another one, so that none can be taken for the next.
fn strokes(round: u32) -> [WindowEvent; 8] {
    let x = (round % 1000) as f32 / 1000.0;
    let code = (round % 40) as u16;
    [
        key(code, true),
        key(code, false),
        pointer(x, 0.25, 0),
        pointer(x, 0.25, LEFT),
        pointer(x, 0.75, LEFT),
        key(code, true),
        pointer(x, 0.75, 0),
        key(code, false),
    ]
}

/// The input for this window that arrived, in order.
pub fn arrived(did: &[Did], window: u32) -> Vec<WindowInput> {
    let of_it = |did: &Did| match did {
        Did::Window(number, input) if *number == window => Some(*input),
        _ => None,
    };
    did.iter().filter_map(of_it).collect()
}

/// What is down on the host's Mac.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Held {
    pub desktop: (BTreeSet<u16>, u8),
    pub window: (BTreeSet<u16>, u8),
}

/// After all of this was done, whoever the window belongs to.
pub fn held(did: &[Did]) -> Held {
    fn change(held: &mut (BTreeSet<u16>, u8), key: Option<(u16, bool)>, buttons: Option<u8>) {
        match key {
            Some((code, true)) => _ = held.0.insert(code),
            Some((code, false)) => _ = held.0.remove(&code),
            None => {}
        }
        held.1 = buttons.unwrap_or(held.1);
    }
    let mut held = Held::default();
    for did in did {
        match did {
            Did::Desktop(InputEvent::Key { code, down, .. }) => change(&mut held.desktop, Some((*code, *down)), None),
            Did::Desktop(InputEvent::Pointer { buttons, .. }) => change(&mut held.desktop, None, Some(*buttons)),
            Did::DesktopLetGo => held.desktop = Default::default(),
            Did::Window(_, WindowInput { event: WindowEvent::Key { code, down, .. }, .. }) => {
                change(&mut held.window, Some((*code, *down)), None);
            }
            Did::Window(_, WindowInput { event: WindowEvent::Pointer { buttons, .. }, .. }) => {
                change(&mut held.window, None, Some(*buttons));
            }
            Did::WindowLetGo(_) => held.window = Default::default(),
            _ => {}
        }
    }
    held
}
