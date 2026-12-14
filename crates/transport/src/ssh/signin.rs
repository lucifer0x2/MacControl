//! Tailscale SSH can hold a connection until the user has signed in again in a
//! browser (its "check mode", every 12 hours by default). The server says so in
//! lines that ssh prints on standard error, and ssh then waits in silence:
//!
//! ```text
//! # Tailscale SSH requires an additional check.
//! # To authenticate, visit: https://login.tailscale.com/a/<code>
//! # Authentication checked with Tailscale SSH.
//! ```

use super::Attendant;
use crate::signal::Hold;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the user has for it. Every new attempt needs a new address, so
/// this is generous.
const SIGN_IN_WAIT: Duration = Duration::from_secs(300);
/// The only site a server may send the user to: what it prints is not ours.
const SIGN_IN_SITE: &str = "https://login.tailscale.com/";
const ACCEPTED: &str = "# Authentication checked with Tailscale SSH";

/// What ssh's messages said about a sign-in, for the thread that waits for
/// the host's first answer.
pub(super) struct SignIn {
    attendant: Arc<dyn Attendant>,
    /// Since when the user is asked to sign in; `None` while nobody is.
    asked: Mutex<Option<Instant>>,
}

impl SignIn {
    pub fn new(attendant: Arc<dyn Attendant>) -> SignIn {
        SignIn { attendant, asked: Mutex::new(None) }
    }

    /// Takes note of one line from ssh.
    pub fn read(&self, line: &str) {
        if let Some(url) = sign_in_url(line) {
            *self.asked.lock().unwrap() = Some(Instant::now());
            self.attendant.sign_in(url);
        } else if line.starts_with(ACCEPTED) && self.asked.lock().unwrap().take().is_some() {
            self.attendant.signed_in();
        }
    }
}

impl Hold for Arc<SignIn> {
    fn holding(&self) -> io::Result<bool> {
        let Some(since) = *self.asked.lock().unwrap() else { return Ok(false) };
        if !self.attendant.still_wanted() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "no longer wanted"));
        }
        if since.elapsed() >= SIGN_IN_WAIT {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "nobody signed in to Tailscale in time"));
        }
        Ok(true)
    }
}

/// The address the user has to visit, if `line` asks for that.
fn sign_in_url(line: &str) -> Option<&str> {
    let url = line.split_whitespace().find(|word| word.starts_with(SIGN_IN_SITE))?;
    let path = &url[SIGN_IN_SITE.len()..];
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_');
    (line.starts_with('#') && !path.is_empty() && path.chars().all(plain)).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    #[derive(Default)]
    struct Person {
        sent_to: Mutex<Vec<String>>,
        done: AtomicBool,
        left: AtomicBool,
    }

    impl Attendant for Person {
        fn sign_in(&self, url: &str) {
            self.sent_to.lock().unwrap().push(url.to_string());
        }
        fn signed_in(&self) {
            self.done.store(true, SeqCst);
        }
        fn still_wanted(&self) -> bool {
            !self.left.load(SeqCst)
        }
    }

    const ASK: &str = "# To authenticate, visit: https://login.tailscale.com/a/1a2b3c";

    #[test]
    fn the_wait_is_held_from_the_request_until_it_is_accepted() {
        let person = Arc::new(Person::default());
        let sign_in = Arc::new(SignIn::new(person.clone()));
        sign_in.read("# Tailscale SSH requires an additional check.");
        assert!(!sign_in.holding().unwrap());
        sign_in.read(ASK);
        assert_eq!(*person.sent_to.lock().unwrap(), ["https://login.tailscale.com/a/1a2b3c"]);
        assert!(sign_in.holding().unwrap());
        sign_in.read("# Authentication checked with Tailscale SSH.");
        assert!(person.done.load(SeqCst));
        assert!(!sign_in.holding().unwrap());
    }

    #[test]
    fn leaving_ends_the_wait() {
        let person = Arc::new(Person::default());
        let sign_in = Arc::new(SignIn::new(person.clone()));
        sign_in.read(ASK);
        person.left.store(true, SeqCst);
        assert_eq!(sign_in.holding().unwrap_err().kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn a_server_can_only_send_the_user_to_tailscale() {
        assert_eq!(sign_in_url(ASK), Some("https://login.tailscale.com/a/1a2b3c"));
        for line in [
            "# To authenticate, visit: https://login.tailscale.com.example.org/a/1",
            "# To authenticate, visit: https://login.tailscale.com@example.org/a/1",
            "# To authenticate, visit: http://login.tailscale.com/a/1",
            "# To authenticate, visit: https://login.tailscale.com/",
            "# To authenticate, visit: https://login.tailscale.com/a/1?next=https://example.org",
            "# To authenticate, visit: file:///Applications",
            "see https://login.tailscale.com/a/1",
            "Permission denied (publickey).",
        ] {
            assert_eq!(sign_in_url(line), None, "{line}");
        }
    }
}
