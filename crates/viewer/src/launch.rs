//! Starting the program that shows a remote window (see `window`), one process
//! for each window.
//!
//! The released viewer carries it as an app and has macOS open that app anew
//! every time. A build of cargo's has only the bare program beside the viewer;
//! the Dock shows that too.

mod process;

pub(crate) use process::{end_all, Process};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSString, NSURL};
use std::cell::Cell;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const APP: &str = "MacControlWindow.app";
const PROGRAM: &str = "macremote-window";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Helper {
    /// The one that came with this program, wherever the two are when it is
    /// started: the user can move an app while it runs.
    Own,
    App(PathBuf),
    Bare(PathBuf),
}

/// What the helper is started with. Other users of this Mac can see the
/// arguments, so nothing about the window belongs there.
#[derive(Default, Clone)]
pub struct Start {
    pub arguments: Vec<String>,
    /// Added to the environment it would have anyway.
    pub environment: Vec<(String, String)>,
    /// Bring it to the front, as for a window the user has just opened.
    pub activate: bool,
}

/// A helper that has been started. It may have ended since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Started {
    pub pid: i32,
}

impl Started {
    /// The helper as macOS lists it; `None` once it has ended, and for a bare
    /// program until it is far enough to be an app.
    pub fn application(&self) -> Option<Retained<NSRunningApplication>> {
        NSRunningApplication::runningApplicationWithProcessIdentifier(self.pid)
    }
}

impl Helper {
    /// The one that came with this program, if it did.
    pub fn find() -> Option<Helper> {
        Helper::beside(&this_program()?).map(|_| Helper::Own)
    }

    fn beside(program: &Path) -> Option<Helper> {
        let directory = program.parent()?;
        let app = directory.parent()?.join("Helpers").join(APP);
        if app.join("Contents/MacOS").join(PROGRAM).exists() {
            return Some(Helper::App(app));
        }
        // Cargo puts its tests and examples one level below the programs.
        let mut bare = [directory, directory.parent()?].into_iter().map(|directory| directory.join(PROGRAM));
        bare.find(|path| path.is_file()).map(Helper::Bare)
    }

    /// Starts another one, whether or not some are running. `done` learns how that
    /// went, on a thread of macOS's or on this one.
    pub fn start(&self, start: &Start, done: impl FnOnce(Result<Started, String>) + Send + 'static) {
        match self {
            Helper::Own => match this_program().and_then(|program| Helper::beside(&program)) {
                Some(helper) => helper.start(start, done),
                None => done(Err("the program for remote windows is missing".into())),
            },
            Helper::App(app) => open(app, start, done),
            Helper::Bare(program) => done(spawn(program, start)),
        }
    }
}

/// Where this program is now. What the standard library says is where it was
/// when it started, which has to do for one that was replaced since.
fn this_program() -> Option<PathBuf> {
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer has the size given.
    let length =
        unsafe { libc::proc_pidpath(libc::getpid(), path.as_mut_ptr().cast(), libc::PROC_PIDPATHINFO_MAXSIZE as u32) };
    if length > 0 {
        path.truncate(length as usize);
        return Some(PathBuf::from(OsString::from_vec(path)));
    }
    std::env::current_exe().ok()?.canonicalize().ok()
}

/// Opens an app as the Finder does, or brings it forward if it is open.
pub(crate) fn open_app(app: &Path, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setActivates(true);
    open_with(app, &configuration, move |outcome| done(outcome.map(drop)));
}

fn open(app: &Path, start: &Start, done: impl FnOnce(Result<Started, String>) + Send + 'static) {
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setCreatesNewApplicationInstance(true);
    // Else another copy of MacControl could lend its helper.
    configuration.setAllowsRunningApplicationSubstitution(false);
    configuration.setAddsToRecentItems(false);
    configuration.setActivates(start.activate);
    let strings = |texts: &mut dyn Iterator<Item = &String>| texts.map(|text| NSString::from_str(text)).collect();
    let arguments: Vec<_> = strings(&mut start.arguments.iter());
    configuration.setArguments(&NSArray::from_retained_slice(&arguments));
    let names: Vec<_> = strings(&mut start.environment.iter().map(|(name, _)| name));
    let values: Vec<_> = strings(&mut start.environment.iter().map(|(_, value)| value));
    let names: Vec<&NSString> = names.iter().map(|name| &**name).collect();
    configuration.setEnvironment(&NSDictionary::from_retained_objects(&names, &values));
    open_with(app, &configuration, done);
}

fn open_with(
    app: &Path,
    configuration: &NSWorkspaceOpenConfiguration,
    done: impl FnOnce(Result<Started, String>) + Send + 'static,
) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&app.to_string_lossy()));
    // macOS calls this once, but says so nowhere in the type.
    let done = Cell::new(Some(done));
    let finished = RcBlock::new(move |application: *mut NSRunningApplication, error: *mut NSError| {
        // SAFETY: each is null or valid for the length of this call.
        let (application, error) = unsafe { (application.as_ref(), error.as_ref()) };
        let outcome = match application {
            Some(application) => Ok(Started { pid: application.processIdentifier() }),
            None => Err(error.map_or("macOS gave no reason".into(), |error| error.localizedDescription().to_string())),
        };
        if let Some(done) = done.take() {
            done(outcome);
        }
    });
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
        &url,
        configuration,
        Some(&finished),
    );
}

fn spawn(program: &Path, start: &Start) -> Result<Started, String> {
    let mut child = Command::new(program)
        .args(&start.arguments)
        .envs(start.environment.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let started = Started { pid: child.id() as i32 };
    // Somebody has to take in how it ended.
    std::thread::spawn(move || child.wait());
    Ok(started)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Folder {
            Folder(std::env::temp_dir().join(format!("mr-launch-{test}-{}", std::process::id())))
        }

        fn file(&self, path: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_app_brings_its_helper_along() {
        let folder = Folder::new("app");
        let viewer = folder.file("MacControl.app/Contents/MacOS/macremote-viewer");
        assert_eq!(Helper::beside(&viewer), None);
        folder.file("MacControl.app/Contents/Helpers/MacControlWindow.app/Contents/MacOS/macremote-window");
        let app = folder.0.join("MacControl.app/Contents/Helpers/MacControlWindow.app");
        assert_eq!(Helper::beside(&viewer), Some(Helper::App(app)));
    }

    #[test]
    fn a_build_of_cargos_has_the_bare_program_beside_it() {
        let folder = Folder::new("cargo");
        let (viewer, test) = (folder.file("debug/macremote-viewer"), folder.file("debug/deps/e2e-1234"));
        assert_eq!(Helper::beside(&viewer), None);
        let window = folder.file("debug/macremote-window");
        assert_eq!(Helper::beside(&viewer), Some(Helper::Bare(window.clone())));
        assert_eq!(Helper::beside(&test), Some(Helper::Bare(window)));
    }

    #[test]
    fn a_program_that_cannot_be_started_is_reported() {
        let (send, receive) = std::sync::mpsc::channel();
        let missing = Helper::Bare("/nonexistent/macremote-window".into());
        missing.start(&Start::default(), move |outcome| send.send(outcome).unwrap());
        assert!(receive.recv().unwrap().is_err());
    }

    #[test]
    fn a_started_program_gets_its_arguments_and_environment() {
        let folder = Folder::new("start");
        let answer = folder.file("answer");
        let start = Start {
            arguments: vec!["-c".into(), format!("echo \"$WORD\" $0 > '{}'", answer.display()), "argument".into()],
            environment: vec![("WORD".into(), "variable".into())],
            activate: false,
        };
        let started = spawn(Path::new("/bin/sh"), &start).unwrap();
        assert!(started.pid > 0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while fs::read_to_string(&answer).unwrap() != "variable argument\n" {
            assert!(std::time::Instant::now() < deadline, "no answer");
            std::thread::yield_now();
        }
    }
}
