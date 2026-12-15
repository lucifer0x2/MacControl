//! One window of another Mac as an app of this one. MacControl starts it, once
//! for every remote window.

use macremote_viewer::window;

const USAGE: &str = "usage: macremote-window [--demo [--title TITLE] [--app NAME] [--host LABEL] [--icon FILE.png]]

MacControl starts this program by itself for every remote window. Without
arguments and not started by MacControl, it opens the app it is part of. With
--demo it shows an empty window that stands for the given app, to try out the
Dock.";

fn main() {
    // The window's socket comes in the environment, so it is looked at before
    // there is a second thread.
    let mut arguments = std::env::args().skip(1);
    let outcome = match arguments.next().as_deref() {
        None => window::run(),
        Some("--demo") => window::run_demo(arguments),
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return;
        }
        Some(other) => Err(format!("unknown argument {other}")),
    };
    if let Err(problem) = outcome {
        eprintln!("macremote-window: {problem}\n{USAGE}");
        std::process::exit(2);
    }
}
