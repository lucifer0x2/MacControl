//! Between ssh, which may have to wait until the user has signed in to
//! Tailscale again, and the user interface, which sends the user there.

use super::target::Target;
use super::Ui;
use macremote_transport::ssh::Attendant;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;

/// One attempt to reach the host.
pub(super) struct SignIn {
    ui: Arc<dyn Ui>,
    target: Arc<Target>,
    generation: u64,
    /// The user was sent to the browser and is not known to have finished.
    pending: AtomicBool,
}

impl SignIn {
    pub fn new(ui: Arc<dyn Ui>, target: Arc<Target>, generation: u64) -> Arc<SignIn> {
        Arc::new(SignIn { ui, target, generation, pending: AtomicBool::new(false) })
    }

    /// Whether the attempt ended while the sign-in was still open. Another
    /// one would open another browser tab, so it must not follow by itself.
    pub fn left_open(&self) -> bool {
        self.pending.load(SeqCst)
    }
}

impl Attendant for SignIn {
    fn sign_in(&self, url: &str) {
        // A second request within one attempt does not get a second tab.
        if !self.pending.swap(true, SeqCst) && self.still_wanted() {
            self.ui.status("Waiting for your Tailscale sign-in in the browser…".to_string());
            self.ui.sign_in(url);
        }
    }

    fn signed_in(&self) {
        self.pending.store(false, SeqCst);
        self.ui.status("Signed in to Tailscale, connecting…".to_string());
    }

    fn still_wanted(&self) -> bool {
        self.target.holds(self.generation)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Route;
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Browser(Mutex<Vec<String>>);

    impl Ui for Browser {
        fn hello(&self, _width: u32, _height: u32) {}
        fn status(&self, _text: String) {}
        fn connected(&self, _connected: bool) {}
        fn failed(&self, _error: String) {}
        fn sign_in(&self, url: &str) {
            self.0.lock().unwrap().push(url.to_string());
        }
    }

    #[test]
    fn one_attempt_opens_one_tab_and_only_while_the_host_is_wanted() {
        let (browser, target) = (Arc::new(Browser::default()), Arc::new(Target::default()));
        let route = Route { peer: "a@b".into(), remote_command: "x".into(), options: Default::default() };
        target.set(Some(Arc::new(route)), false);
        let attempt = SignIn::new(browser.clone(), target.clone(), target.wait().generation);
        assert!(!attempt.left_open());
        attempt.sign_in("https://one");
        attempt.sign_in("https://two");
        assert_eq!(*browser.0.lock().unwrap(), ["https://one"]);
        assert!(attempt.left_open() && attempt.still_wanted());
        attempt.signed_in();
        assert!(!attempt.left_open());

        target.set(None, false);
        assert!(!attempt.still_wanted());
        attempt.sign_in("https://three");
        assert_eq!(browser.0.lock().unwrap().len(), 1);
    }
}
