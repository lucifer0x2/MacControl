//! MacControl host: shares this Mac's main display with one viewer at a time.
//!
//! Meant to run as a LaunchAgent in the user's GUI session from a signed app
//! bundle, so that the Screen Recording and Accessibility grants attach to it.
//! `macremote-host on` installs that agent and `off` removes it.

mod adapt;
mod agent;
mod args;
mod capture;
mod cf;
mod control;
mod display;
mod encoder;
mod input;
mod lock;
mod log;
mod other_host;
mod power;
mod sendq;
mod serve;
mod session;
mod shutdown;
mod status_file;

use macremote_transport::local;
use std::path::PathBuf;

const USAGE: &str = "usage: macremote-host on [OPTIONS]   turn remote control of this Mac on: run the host
                                     now and at every login, with these options
       macremote-host off            turn it off: stop the host, which ends any session,
                                     and keep it off at login
       macremote-host status         on or off, the host's permissions, who is connected
       macremote-host [OPTIONS]      run the host in this process (what `on` installs)
       macremote-host signal [--socket PATH]
                                     run over ssh by the viewer: joins its standard input
                                     and output to the running host's signalling socket

Use the copy inside MacRemoteHost.app, which the permissions belong to:
  ~/Applications/MacRemoteHost.app/Contents/MacOS/macremote-host

OPTIONS
  --socket     the signalling socket (default ~/.macremote/signal.sock)
  --chroma444  encode 4:4:4 instead of 4:2:0
  --bitrate    hold this bitrate instead of adapting (for measurements)
  --pace       fastest rate packets are spaced at, in Mbps (default 60)
  --cc         congestion control: ceiling (default), cubic or bbr
  --datagram-video  send video as datagrams with recovery frames instead of
               on the ordered stream
  --frame-streams  send every video frame on a QUIC stream of its own, with
               recovery frames
  --verbose    log every feedback message from the viewer
  --check      print the permission and lock state, then exit";

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = all.split_first().map_or(("", &[][..]), |(first, rest)| (first.as_str(), rest));
    let outcome = match command {
        "on" => control::on(rest),
        "off" => nothing_more(command, rest).and_then(|_| control::off()),
        "status" => nothing_more(command, rest).and_then(|_| control::status()),
        "signal" => signal(rest),
        // For the running host only, see `display`.
        display::SIZE_COMMAND => {
            display::print_size();
            return;
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            return;
        }
        _ => match args::parse(&all) {
            Ok(parsed) => serve::run(parsed, &all),
            Err(message) => Err(message),
        },
    };
    if let Err(message) = outcome {
        eprintln!("macremote-host: {message}\n(see macremote-host --help)");
        std::process::exit(2);
    }
}

fn nothing_more(command: &str, rest: &[String]) -> Result<(), String> {
    match rest.first() {
        Some(extra) => Err(format!("{command} takes no arguments, not {extra}")),
        None => Ok(()),
    }
}

/// Run by the viewer over ssh. Nothing but the relayed lines and one `fail`
/// line may reach standard output: the viewer reads it as signalling.
fn signal(rest: &[String]) -> Result<(), String> {
    let socket = match rest {
        [] => local::default_socket_path(),
        [flag, path] if flag == "--socket" => PathBuf::from(path),
        _ => return Err("signal takes only --socket PATH".into()),
    };
    if let Err(error) = local::relay(&socket) {
        if agent::installed() {
            println!("fail the host is not reachable at {}: {error}", socket.display());
        } else {
            println!("fail remote control is off on this Mac; turn it on there with `macremote-host on`");
        }
        std::process::exit(1);
    }
    Ok(())
}
