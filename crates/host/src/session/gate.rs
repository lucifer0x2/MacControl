//! Lets pictures through until it is closed, whatever the capture still does.

use std::sync::Mutex;

/// The system stops a stream in its own time, and a picture may just be on its
/// way to the encoder when the session is done with the capture. Closing waits
/// for that one: were it only told to stop, it could arrive after the encoder
/// was paused and resumed, and pass for a new picture.
pub struct Gate {
    open: Mutex<bool>,
}

impl Gate {
    pub fn open() -> Gate {
        Gate { open: Mutex::new(true) }
    }

    /// Runs `act` unless the gate is closed.
    pub fn pass(&self, act: impl FnOnce()) {
        let open = self.open.lock().unwrap();
        if *open {
            act();
        }
    }

    /// Returns once nothing is passing. Nothing does after that.
    pub fn close(&self) {
        *self.open.lock().unwrap() = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn closing_waits_for_what_is_passing_and_lets_nothing_through_after_it() {
        let gate = Arc::new(Gate::open());
        let ((inside, entered), (go_on, held)) = (mpsc::channel(), mpsc::channel::<()>());
        let callback = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                gate.pass(|| {
                    inside.send(()).unwrap();
                    held.recv().unwrap();
                })
            })
        };
        entered.recv_timeout(SOON).unwrap();
        let (closed, is_closed) = mpsc::channel();
        let closing = gate.clone();
        std::thread::spawn(move || {
            closing.close();
            closed.send(()).unwrap();
        });
        assert!(is_closed.recv_timeout(Duration::from_millis(50)).is_err(), "a picture is still passing");
        go_on.send(()).unwrap();
        is_closed.recv_timeout(SOON).unwrap();
        callback.join().unwrap();
        gate.pass(|| panic!("closed"));
    }
}
