//! Putting the host the viewer carries in the place of the installed one.

use super::{APP, PROGRAM};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

/// Whether there is a carried host and it is not the installed one.
pub(super) fn differs(carried: Option<&Path>, installed: &Path) -> bool {
    let program = |app: &Path| fs::read(app.join(PROGRAM)).ok();
    carried.is_some_and(|carried| program(carried) != program(installed))
}

/// The old app makes way only once the new one is complete.
pub(super) fn install(carried: &Path, installed: &Path) -> Result<(), String> {
    let failed = |error: io::Error| format!("cannot install {}: {error}", installed.display());
    let staging = Staging::beside(installed).map_err(failed)?;
    let fresh = staging.0.join(APP);
    // ditto keeps the signature and the permission bits.
    let copied = Command::new("/usr/bin/ditto").arg(carried).arg(&fresh).output().map_err(failed)?;
    if !copied.status.success() {
        return Err(format!("cannot install the host: {}", last_line(&copied.stderr)));
    }
    if installed.exists() {
        fs::remove_dir_all(installed).map_err(failed)?;
    }
    fs::rename(&fresh, installed).map_err(failed)
}

/// A directory nobody else uses, on the same volume as the installed app so
/// that the copy can be moved into place. Dropping it removes it.
struct Staging(PathBuf);

impl Staging {
    fn beside(installed: &Path) -> io::Result<Staging> {
        let parent = installed.parent().unwrap_or(Path::new("/"));
        fs::create_dir_all(parent)?;
        let mut attempt = 0;
        loop {
            let dir = parent.join(format!(".MacRemoteHost-{}-{attempt}", std::process::id()));
            match fs::create_dir(&dir) {
                // Somebody else's, whatever is in it.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => attempt += 1,
                made => return made.map(|()| Staging(dir)),
            }
        }
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn last_line(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr).lines().last().unwrap_or("no reason given").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory for one test, with a carried host in it.
    fn prepare(test: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("mr-install-{test}-{}", std::process::id()));
        let carried = host(&dir.join("carried"), "new");
        (dir, carried)
    }

    fn host(parent: &Path, content: &str) -> PathBuf {
        let app = parent.join(APP);
        fs::create_dir_all(app.join(PROGRAM).parent().unwrap()).unwrap();
        fs::write(app.join(PROGRAM), content).unwrap();
        app
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_carried_host_replaces_an_older_one_and_then_no_longer_differs() {
        let (dir, carried) = prepare("replace");
        let installed = host(&dir.join("Applications"), "old");
        assert!(!differs(None, &installed), "nothing to install");
        assert!(differs(Some(&carried), &installed));
        install(&carried, &installed).unwrap();
        assert!(!differs(Some(&carried), &installed));
        assert_eq!(fs::read(installed.join(PROGRAM)).unwrap(), b"new");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn it_is_installed_where_there_was_none_nor_a_folder_for_it() {
        let (dir, carried) = prepare("first");
        let installed = dir.join("Applications").join(APP);
        assert!(differs(Some(&carried), &installed));
        install(&carried, &installed).unwrap();
        assert!(!differs(Some(&carried), &installed));
        assert_eq!(names_in(installed.parent().unwrap()), [APP]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_that_was_there_before_is_touched() {
        let (dir, carried) = prepare("others");
        let applications = dir.join("Applications");
        let installed = applications.join(APP);
        // The name a staging directory of this process would have first.
        let taken = format!(".MacRemoteHost-{}-0", std::process::id());
        let before = [taken.as_str(), "MacRemoteHost.new"];
        for name in before {
            fs::create_dir_all(applications.join(name)).unwrap();
            fs::write(applications.join(name).join("mine"), "precious").unwrap();
        }
        install(&carried, &installed).unwrap();
        assert!(install(&dir.join("missing"), &installed).is_err());
        assert_eq!(names_in(&applications), [taken.as_str(), APP, "MacRemoteHost.new"]);
        for name in before {
            assert_eq!(fs::read(applications.join(name).join("mine")).unwrap(), b"precious");
        }
        assert_eq!(fs::read(installed.join(PROGRAM)).unwrap(), b"new", "a failed copy leaves it alone");
        fs::remove_dir_all(&dir).unwrap();
    }
}
