//! Timestamped lines on stderr; launchd writes them to the agent's log file.

use std::time::{SystemTime, UNIX_EPOCH};

/// The time of day in UTC, as the log lines show it: `08:12:03.417Z`.
pub fn clock() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let (h, m, s) = ((secs / 3600) % 24, (secs / 60) % 60, secs % 60);
    format!("{h:02}:{m:02}:{s:02}.{:03}Z", now.subsec_millis())
}

fn line(level: &str, msg: &str) {
    eprintln!("{} {level} {msg}", clock());
}

pub fn info(msg: &str) {
    line("info", msg);
}

pub fn warn(msg: &str) {
    line("warn", msg);
}
