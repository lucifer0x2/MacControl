//! The program started by itself, for example from an entry that the user kept
//! in the Dock. There is no window to show then, and no host to ask for one, so
//! it opens MacControl, where the user can pick one.

use crate::launch::open_app;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

const OPENED_WITHIN: Duration = Duration::from_secs(10);

/// Opens the app this program is part of, if it is part of one.
pub(super) fn open_maccontrol() -> Result<(), String> {
    let program = std::env::current_exe().and_then(|path| path.canonicalize()).map_err(|error| error.to_string())?;
    let app = enclosing_app(&program).ok_or("MacControl starts this program for every remote window")?;
    let (send, opened) = mpsc::channel();
    open_app(app, move |outcome| {
        let _ = send.send(outcome);
    });
    opened.recv_timeout(OPENED_WITHIN).unwrap_or(Err("macOS did not open MacControl in time".into()))
}

/// The app whose helper this program is the program of.
fn enclosing_app(program: &Path) -> Option<&Path> {
    let helper = app_around(program.parent()?, "MacOS")?;
    app_around(helper.parent()?, "Helpers")
}

/// The app with this folder in its `Contents`.
fn app_around<'a>(folder: &'a Path, name: &str) -> Option<&'a Path> {
    let contents = folder.parent().filter(|contents| folder.ends_with(name) && contents.ends_with("Contents"))?;
    contents.parent().filter(|app| app.extension().is_some_and(|extension| extension == "app"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_around_the_helper_is_found() {
        let program = "/Apps/MacControl.app/Contents/Helpers/MacControlWindow.app/Contents/MacOS/macremote-window";
        assert_eq!(enclosing_app(Path::new(program)), Some(Path::new("/Apps/MacControl.app")));
    }

    #[test]
    fn a_helper_by_itself_has_no_app_around_it() {
        for program in [
            "/Apps/MacControlWindow.app/Contents/MacOS/macremote-window",
            "/target/debug/macremote-window",
            "/Apps/Other/Contents/Helpers/MacControlWindow.app/Contents/MacOS/macremote-window",
            "/Apps/MacControl.app/Contents/Other/MacControlWindow.app/Contents/MacOS/macremote-window",
            "macremote-window",
        ] {
            assert_eq!(enclosing_app(Path::new(program)), None, "{program}");
        }
    }
}
