//! How to reach the host: who to ssh to, what to run there, and with which
//! transport settings.

use macremote_transport::{ssh, Connection, Options};
use std::io;
use std::sync::Arc;

/// Run on the host Mac by its login shell, which expands `$HOME`.
pub const DEFAULT_REMOTE_COMMAND: &str =
    "\"$HOME/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host\" signal";

#[derive(Debug, Clone)]
pub struct Route {
    /// ssh destination of the host Mac, `user@host`.
    pub peer: String,
    /// Command that joins the ssh session to the host's signalling socket.
    pub remote_command: String,
    pub options: Options,
}

impl Route {
    /// Signals over ssh, opens the direct path and connects. The ssh session
    /// ends when this returns: nothing but signalling ever passes through it.
    /// `attendant` hears of it when ssh waits for the user to sign in.
    pub fn connect(&self, log: &dyn Fn(&str), attendant: Arc<dyn ssh::Attendant>) -> io::Result<Connection> {
        let (channel, mut session) = ssh::open(&self.peer, &self.remote_command, attendant)?;
        macremote_transport::offer(channel, &self.options, log)
            .map_err(|error| session.failure().map_or(error, io::Error::other))
    }
}

/// What the user typed as the host's address, as ssh should get it: `user@host`,
/// `host`, or a name from `~/.ssh/config`.
pub fn check_peer(typed: &str) -> Result<String, &'static str> {
    let peer = typed.trim();
    if peer.is_empty() {
        return Err("Type the host Mac's address, such as user@host.");
    }
    if peer.starts_with('-') {
        return Err("An address cannot start with a dash.");
    }
    if peer.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("An address has no spaces in it.");
    }
    if peer.len() > 255 {
        return Err("That address is too long.");
    }
    Ok(peer.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_checked_and_trimmed() {
        assert_eq!(check_peer("  user@studio-mac\n").as_deref(), Ok("user@studio-mac"));
        assert_eq!(check_peer("studio").as_deref(), Ok("studio"));
        for bad in ["", "   ", "-oProxyCommand=x", "user @host", "a\tb"] {
            assert!(check_peer(bad).is_err(), "{bad:?}");
        }
        assert!(check_peer(&"a".repeat(256)).is_err());
    }
}
