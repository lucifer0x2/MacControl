//! MacControl viewer: shows the host's screen in a window and sends it input.

use macremote_proto::InputEvent;
use macremote_viewer::app;
use macremote_viewer::display::DecodeCheck;
use macremote_viewer::net::{self, check_peer, Link, Route, DEFAULT_REMOTE_COMMAND};
use std::sync::Arc;
use std::time::Duration;

/// Long enough for the path to be open.
const NUDGE_AFTER: Duration = Duration::from_secs(10);
const WIGGLE_EVERY: Duration = Duration::from_millis(16);
const USAGE: &str = "usage: macremote-viewer [--peer USER@HOST] [--remote-command CMD] [--keep-cursor] [--no-desktop]
                        [--headless SECONDS [--wiggle]]

  --peer            ssh destination of the host Mac (or set MACREMOTE_PEER).
                    Without it the window asks for one.
  --remote-command  what ssh runs there to reach the host's signalling socket
                    (default: the installed MacRemoteHost.app with `signal`)
  --keep-cursor     keep this Mac's cursor visible over the video
  --no-desktop      start with Remote Desktop switched off: with the host's
                    windows to pick from, or if --headless without any picture.
                    Needs a host that can show single windows
  --headless        no window: receive for this many seconds, print the status
                    line every five, then exit (for measurements). Frames are
                    decoded but not shown. After ten seconds it moves the
                    host's pointer to mid-screen once.
  --wiggle          with --headless: from then on keep the host's pointer
                    circling there, so that a still screen produces frames";

fn main() {
    let mut peer = std::env::var("MACREMOTE_PEER").ok();
    let mut remote_command = DEFAULT_REMOTE_COMMAND.to_string();
    let mut keep_cursor = false;
    let mut headless = None;
    let mut wiggle = false;
    let mut desktop = true;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage_error(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--peer" => peer = Some(value()),
            "--remote-command" => remote_command = value(),
            "--keep-cursor" => keep_cursor = true,
            "--wiggle" => wiggle = true,
            "--no-desktop" => desktop = false,
            "--headless" => {
                let seconds = value().parse::<u64>().unwrap_or_else(|_| usage_error("--headless needs seconds"));
                headless = Some(Duration::from_secs(seconds));
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return;
            }
            other => usage_error(&format!("unknown argument {other}")),
        }
    }
    let peer = peer.map(|peer| check_peer(&peer).unwrap_or_else(|problem| usage_error(problem)));
    match headless {
        Some(duration) => {
            let peer = peer.unwrap_or_else(|| usage_error("--headless needs --peer"));
            let route = Route { peer, remote_command, options: Default::default() };
            let link = Link::new();
            link.start(Some(Box::new(DecodeCheck::default())), Arc::new(Headless));
            link.set_desktop(desktop);
            link.set_desktop_focused(true);
            link.connect(route, true);
            // One harmless input event, so the host's log shows whether
            // input arrives: the pointer goes to the middle of its screen.
            std::thread::sleep(NUDGE_AFTER.min(duration));
            let pointer = |x: f32, y: f32| InputEvent::Pointer { x, y, buttons: 0, clicks: 0 };
            link.desktop_input(pointer(0.5, 0.5));
            let rest = duration.saturating_sub(NUDGE_AFTER);
            let started = std::time::Instant::now();
            while wiggle && started.elapsed() < rest {
                let angle = started.elapsed().as_secs_f32() * 4.0;
                link.desktop_input(pointer(0.5 + 0.05 * angle.cos(), 0.5 + 0.08 * angle.sin()));
                std::thread::sleep(WIGGLE_EVERY);
            }
            std::thread::sleep(rest.saturating_sub(started.elapsed()));
            eprintln!("summary: {}", link.summary());
            link.close();
        }
        None => app::run(app::Start { peer, remote_command, keep_cursor, desktop }),
    }
}

/// The status line already goes to standard error every five seconds.
struct Headless;

impl net::Ui for Headless {
    fn hello(&self, width: u32, height: u32) {
        eprintln!("host display {width}x{height}");
    }
    fn status(&self, _text: String) {}
    fn connected(&self, connected: bool) {
        eprintln!("{}", if connected { "connected" } else { "disconnected" });
    }
    fn failed(&self, error: String) {
        eprintln!("gave up: {error}");
    }
    /// ssh has already printed the address.
    fn sign_in(&self, _url: &str) {}
    fn views_missing(&self) {
        eprintln!("gave up: the host can only be used with its desktop");
    }
}

fn usage_error(message: &str) -> ! {
    eprintln!("{message}\n{USAGE}");
    std::process::exit(2);
}
