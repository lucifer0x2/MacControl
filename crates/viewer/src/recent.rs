//! The hosts this viewer connected to, newest first, for the address field.
//! Kept in `~/Library/Application Support/MacRemote/recent-hosts`, one per line.

use std::fs;
use std::path::PathBuf;

const KEEP: usize = 8;

fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join("Library/Application Support/MacRemote/recent-hosts"))
}

pub fn load() -> Vec<String> {
    let text = path().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).take(KEEP).collect()
}

/// Puts `peer` first. A failure to save costs only the convenience.
pub fn remember(peer: &str) {
    let Some(path) = path() else { return };
    let text = with_first(load(), peer).join("\n") + "\n";
    let saved = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::write(&path, text));
    if let Err(error) = saved {
        eprintln!("cannot save the recent hosts in {}: {error}", path.display());
    }
}

fn with_first(mut hosts: Vec<String>, peer: &str) -> Vec<String> {
    hosts.retain(|host| host != peer);
    hosts.insert(0, peer.to_string());
    hosts.truncate(KEEP);
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_comes_first_once_and_the_list_stays_short() {
        let hosts: Vec<String> = (0..KEEP).map(|n| format!("h{n}")).collect();
        let updated = with_first(hosts.clone(), "h3");
        assert_eq!(updated[..4], ["h3", "h0", "h1", "h2"]);
        assert_eq!(updated.len(), KEEP);
        let updated = with_first(hosts, "new");
        assert_eq!((updated[0].as_str(), updated.len()), ("new", KEEP));
        assert!(!updated.contains(&format!("h{}", KEEP - 1)));
    }
}
