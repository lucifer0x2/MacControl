//! A remote window without a remote: what it stands for comes from the command
//! line. For trying out how macOS treats these windows.

use super::{Handle, Identity, Source, Voice};
use crate::display::VideoSink;
use macremote_proto::MAX_ICON_LEN;
use std::fs::File;
use std::io::Read;

pub(super) struct Demo(Identity);

impl Demo {
    /// Reads what follows `--demo`: names and values in turn.
    pub fn from_arguments(mut arguments: impl Iterator<Item = String>) -> Result<Demo, String> {
        let mut identity = Identity::default();
        while let Some(name) = arguments.next() {
            let value = arguments.next().ok_or_else(|| format!("{name} needs a value"))?;
            match name.as_str() {
                "--title" => identity.title = value,
                "--app" => identity.app = value,
                "--host" => identity.host = value,
                "--icon" => identity.icon = Some(read(&value).map_err(|error| format!("{value}: {error}"))?),
                _ => return Err(format!("unknown argument {name}")),
            }
        }
        Ok(Demo(identity))
    }
}

impl Source for Demo {
    fn voice(&self) -> Voice {
        Voice::default()
    }

    fn run(self, window: Handle, _sink: VideoSink) {
        window.on_main(|ui| ui.open(self.0));
        loop {
            std::thread::park();
        }
    }
}

/// No more than it takes to see that the file is too large.
fn read(path: &str) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(MAX_ICON_LEN as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo(arguments: &[&str]) -> Result<Demo, String> {
        Demo::from_arguments(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn the_command_line_says_what_the_window_stands_for() {
        let Ok(Demo(identity)) = demo(&["--title", "Notes", "--app", "TextEdit", "--host", "studio"]) else {
            panic!("these are good");
        };
        assert_eq!((identity.title, identity.app, identity.host), ("Notes".into(), "TextEdit".into(), "studio".into()));
        assert!(identity.icon.is_none());
    }

    #[test]
    fn a_mistake_is_named() {
        assert_eq!(demo(&["--title"]).err().unwrap(), "--title needs a value");
        assert_eq!(demo(&["--colour", "red"]).err().unwrap(), "unknown argument --colour");
        assert!(demo(&["--icon", "/nonexistent/icon.png"]).err().unwrap().starts_with("/nonexistent/icon.png: "));
    }
}
