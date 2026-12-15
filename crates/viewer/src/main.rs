//! MacControl viewer: shows the host's screen in a window and sends it input.

use macremote_viewer::app;
use macremote_viewer::headless::{self, Plan, Scroll};
use macremote_viewer::net::{check_peer, Route, DEFAULT_REMOTE_COMMAND};
use std::time::Duration;

const USAGE: &str = "usage: macremote-viewer [--peer USER@HOST] [--remote-command CMD] [--keep-cursor] [--no-desktop]
                        [--stun HOST:PORT,HOST:PORT]
                        [--headless SECONDS [--wiggle] [--window NAME [--scroll X,Y,N] [--keys N] [--toggles N]]]

  --peer            ssh destination of the host Mac (or set MACREMOTE_PEER).
                    Without it the window asks for one.
  --remote-command  what ssh runs there to reach the host's signalling socket
                    (default: the installed MacRemoteHost.app with `signal`)
  --keep-cursor     keep this Mac's cursor visible over the video
  --no-desktop      start with Remote Desktop switched off: with the host's
                    windows to pick from, or if --headless without any picture.
                    Needs a host that can show single windows
  --stun            these STUN servers instead of the public ones, for a
                    test network that has its own (two at least; the host
                    needs the same with its own --stun)
  --headless        no window: receive for this many seconds, print the status
                    line every five, then exit (for measurements). Frames are
                    decoded but not shown. After ten seconds it moves the
                    host's pointer to mid-screen once.
  --wiggle          with --headless: from then on keep the host's pointer
                    circling there, so that a still screen produces frames
  --window          with --headless: open the first of the host's windows
                    whose app or title has NAME in it, and say how soon its
                    first picture came. Exits with 1 if anything went wrong
  --toggles         with --window: switch Desktop on and off N times while
                    the window is open, and check that the window goes on
                    and that Desktop sends nothing once it is off
  --scroll          with --window: one gesture of scrolling at X,Y (0..1 from
                    the window's top left) of N steps of ten points, down the
                    page for N > 0 and up for N < 0, before any keys
  --keys            with --window: click once into the middle of the window,
                    then type the key A N times, before any toggles";

fn main() {
    let mut peer = std::env::var("MACREMOTE_PEER").ok();
    let mut remote_command = DEFAULT_REMOTE_COMMAND.to_string();
    let mut keep_cursor = false;
    let mut headless = None;
    let mut wiggle = false;
    let mut desktop = true;
    let mut window = None;
    let mut toggles = 0;
    let mut keys = 0;
    let mut scroll = None;
    let mut transport = macremote_transport::Options::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage_error(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--peer" => peer = Some(value()),
            "--remote-command" => remote_command = value(),
            "--keep-cursor" => keep_cursor = true,
            "--wiggle" => wiggle = true,
            "--no-desktop" => desktop = false,
            "--stun" => {
                transport.path.stun_servers =
                    macremote_transport::parse_stun_servers(&value()).unwrap_or_else(|problem| usage_error(&problem));
            }
            "--headless" => {
                let seconds = value().parse::<u64>().unwrap_or_else(|_| usage_error("--headless needs seconds"));
                headless = Some(Duration::from_secs(seconds));
            }
            "--window" => window = Some(value()).filter(|name| !name.is_empty()),
            "--toggles" => toggles = value().parse().unwrap_or_else(|_| usage_error("--toggles needs a number")),
            "--keys" => keys = value().parse().unwrap_or_else(|_| usage_error("--keys needs a number")),
            "--scroll" => {
                let parsed = Scroll::parse(&value()).unwrap_or_else(|| usage_error("--scroll needs X,Y,N"));
                scroll = Some(parsed);
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return;
            }
            other => usage_error(&format!("unknown argument {other}")),
        }
    }
    let peer = peer.map(|peer| check_peer(&peer).unwrap_or_else(|problem| usage_error(problem)));
    let Some(duration) = headless else {
        if window.is_some() || toggles > 0 || keys > 0 || scroll.is_some() {
            usage_error("--window, --scroll, --toggles and --keys need --headless");
        }
        return app::run(app::Start { peer, remote_command, keep_cursor, desktop, transport });
    };
    if (toggles > 0 || keys > 0 || scroll.is_some()) && window.is_none() {
        usage_error("--scroll, --toggles and --keys need --window");
    }
    let peer = peer.unwrap_or_else(|| usage_error("--headless needs --peer"));
    let route = Route { peer, remote_command, options: transport };
    let plan = Plan { route, duration, desktop, wiggle, window, toggles, keys, scroll };
    if let Err(problem) = headless::run(plan) {
        eprintln!("failed: {problem}");
        std::process::exit(1);
    }
}

fn usage_error(message: &str) -> ! {
    eprintln!("{message}\n{USAGE}");
    std::process::exit(2);
}
