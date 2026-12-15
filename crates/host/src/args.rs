//! The host's options, for the host itself and for `macremote-host on`, which
//! checks them before it installs them: a typo found there is better than a
//! LaunchAgent that exits at every start.

use crate::session::{self, VideoMode};
use macremote_transport::{local, Algorithm, Views};
use std::path::PathBuf;
use std::slice::Iter;

pub struct Args {
    pub socket: PathBuf,
    pub session: session::Options,
    pub transport: macremote_transport::Options,
    /// Print the permission and lock state, then exit.
    pub check: bool,
}

/// Reads the options that follow the program name or `on`.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        socket: local::default_socket_path(),
        session: session::Options { chroma_444: false, fixed_bitrate: None, verbose: false, video: VideoMode::Stream },
        // The viewer decides: one that does not know views gets the display.
        transport: macremote_transport::Options { views: Views::Offered, ..Default::default() },
        check: false,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => parsed.socket = PathBuf::from(value(&mut args, arg, "a path")?),
            "--chroma444" => parsed.session.chroma_444 = true,
            "--verbose" => parsed.session.verbose = true,
            "--datagram-video" => parsed.session.video = VideoMode::Datagrams,
            "--frame-streams" => parsed.session.video = VideoMode::FrameStreams,
            "--bitrate" => {
                let mbps = number(&mut args, arg)?.max(0.1);
                parsed.session.fixed_bitrate = Some((mbps * 1e6) as u32);
            }
            "--pace" => parsed.transport.tuning.max_pacing_bps = (number(&mut args, arg)?.max(1.0) * 1e6) as u64,
            "--cc" => {
                let name = value(&mut args, arg, "ceiling, cubic or bbr")?;
                parsed.transport.tuning.algorithm =
                    Algorithm::parse(name).ok_or_else(|| "--cc needs ceiling, cubic or bbr".to_string())?;
            }
            "--stun" => {
                let list = value(&mut args, arg, "HOST:PORT,HOST:PORT")?;
                parsed.transport.path.stun_servers = macremote_transport::parse_stun_servers(list)?;
            }
            "--check" => parsed.check = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(parsed)
}

fn value<'a>(args: &mut Iter<'a, String>, arg: &str, what: &str) -> Result<&'a str, String> {
    args.next().map(String::as_str).ok_or_else(|| format!("{arg} needs {what}"))
}

fn number(args: &mut Iter<'_, String>, arg: &str) -> Result<f64, String> {
    let text = value(args, arg, "a number of Mbps")?;
    text.parse::<f64>().ok().filter(|v| *v >= 0.0).ok_or_else(|| format!("{arg} needs a number of Mbps, not {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn options_are_read() {
        let args = parse(&strings(&["--verbose", "--frame-streams", "--bitrate", "20", "--cc", "bbr"])).unwrap();
        assert!(args.session.verbose && !args.check);
        assert_eq!(args.session.video, VideoMode::FrameStreams);
        assert_eq!(args.session.fixed_bitrate, Some(20_000_000));
        assert_eq!(args.transport.tuning.algorithm, Algorithm::Bbr);
        let lab = parse(&strings(&["--stun", "203.0.113.1:3479,203.0.113.2:3479"])).unwrap();
        assert_eq!(lab.transport.path.stun_servers, ["203.0.113.1:3479", "203.0.113.2:3479"]);
        let none = parse(&[]).unwrap();
        assert_eq!(none.transport.views, Views::Offered);
        assert_eq!((none.session.video, none.session.fixed_bitrate), (VideoMode::Stream, None));
    }

    #[test]
    fn mistakes_are_reported() {
        for (args, message) in [
            (&["--bitrat", "20"][..], "unknown argument --bitrat"),
            (&["--bitrate"][..], "--bitrate needs a number of Mbps"),
            (&["--pace", "fast"][..], "--pace needs a number of Mbps, not fast"),
            (&["--cc", "reno"][..], "--cc needs ceiling, cubic or bbr"),
            (&["--stun", "203.0.113.1"][..], "--stun: 203.0.113.1 is not HOST:PORT"),
        ] {
            assert_eq!(parse(&strings(args)).err().as_deref(), Some(message), "{args:?}");
        }
    }
}
