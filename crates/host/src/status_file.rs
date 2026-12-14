//! What the running host last said about itself, for `macremote-host status`.
//!
//! The command runs with the permissions of the terminal it was typed in, not
//! those of the app, so it cannot ask for the grants itself: the host writes
//! them here when it starts, and who is connected whenever that changes.

use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostStatus {
    pub pid: u32,
    /// The options the host runs with, as given.
    pub options: String,
    pub screen_recording: bool,
    pub accessibility: bool,
    /// Who is connected and since when; `None` while nobody is.
    pub viewer: Option<String>,
}

impl HostStatus {
    fn to_text(&self) -> String {
        let yes_no = |granted: bool| if granted { "granted" } else { "missing" };
        let mut text = format!(
            "pid={}\noptions={}\nscreen_recording={}\naccessibility={}\n",
            self.pid,
            self.options,
            yes_no(self.screen_recording),
            yes_no(self.accessibility),
        );
        if let Some(viewer) = &self.viewer {
            text += &format!("viewer={viewer}\n");
        }
        text
    }

    fn parse(text: &str) -> Option<HostStatus> {
        let field = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
        Some(HostStatus {
            pid: field("pid")?.parse().ok()?,
            options: field("options")?.to_string(),
            screen_recording: field("screen_recording")? == "granted",
            accessibility: field("accessibility")? == "granted",
            viewer: field("viewer").map(str::to_string),
        })
    }
}

/// `~/.macremote/host-status`, next to the signalling socket.
fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".macremote").join("host-status")
}

/// Replaces the file in one step, so that a reader never sees half of it.
pub fn write(status: &HostStatus) {
    let path = path();
    let partial = path.with_extension("partial");
    let written = path.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| {
        fs::write(&partial, status.to_text())?;
        fs::rename(&partial, &path)
    });
    if let Err(error) = written {
        crate::log::warn(&format!("cannot write {}: {error}", path.display()));
    }
}

pub fn read() -> Option<HostStatus> {
    HostStatus::parse(&fs::read_to_string(path()).ok()?)
}

pub fn remove() {
    let _ = fs::remove_file(path());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_reads_back() {
        let mut status = HostStatus {
            pid: 812,
            options: "--verbose --frame-streams".into(),
            screen_recording: true,
            accessibility: false,
            viewer: Some("203.0.113.7:61000 since 08:12:03Z".into()),
        };
        assert_eq!(HostStatus::parse(&status.to_text()), Some(status.clone()));
        status.viewer = None;
        status.options = String::new();
        assert_eq!(HostStatus::parse(&status.to_text()), Some(status));
        assert_eq!(HostStatus::parse("pid=x\n"), None);
    }
}
