//! Measures the transport on the real path with video-like traffic.
//!
//!   macremote-pathtest offer --peer user@host --remote /path/to/macremote-pathtest [options]
//!
//! starts `macremote-pathtest answer` on the peer over ssh, opens the direct
//! path, and has the peer send frames for a while. This side prints how late
//! they arrived; the peer prints (on stderr, which ssh passes through) what
//! QUIC saw. Clocks are not synchronised: delay is the excess over the
//! smallest difference seen.
//!
//! Options (both modes): --cc ceiling|cubic|bbr, --pace MBPS (packet spacing),
//! --window KB, --mbps N, --fps N, --seconds N, --scene FACTOR (a frame this
//! many times larger every five seconds), --stun HOST:PORT,HOST:PORT (other
//! STUN servers: ones inside a VPN make both ends meet there, see
//! `tools/natprobe/stunserver.py`).

use macremote_transport::realtime::Clock;
use macremote_transport::{ssh, Algorithm, Channel, Connection, Options};
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const HEADER: usize = 16; // u32 length, u32 number, u64 send time (us)
const END: u32 = u32::MAX;

#[derive(Clone)]
struct Args {
    mode: String,
    peer: String,
    remote: String,
    cc: String,
    pace: u64,
    window: u64,
    mbps: f64,
    fps: u32,
    seconds: u32,
    scene: f64,
    stun: String,
}

fn parse() -> Args {
    let mut all = std::env::args().skip(1);
    let mut args = Args {
        mode: all.next().unwrap_or_default(),
        peer: String::new(),
        remote: String::new(),
        cc: "ceiling".into(),
        pace: 60,
        window: 256,
        mbps: 12.0,
        fps: 30,
        seconds: 20,
        scene: 6.0,
        stun: String::new(),
    };
    while let Some(flag) = all.next() {
        let value = all.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")));
        let number = || value.parse::<f64>().unwrap_or_else(|_| fail(&format!("{flag} needs a number")));
        match flag.as_str() {
            "--peer" => args.peer = value,
            "--remote" => args.remote = value,
            "--cc" => args.cc = value,
            "--pace" => args.pace = number() as u64,
            "--window" => args.window = number() as u64,
            "--mbps" => args.mbps = number(),
            "--fps" => args.fps = number() as u32,
            "--seconds" => args.seconds = number() as u32,
            "--scene" => args.scene = number(),
            "--stun" => args.stun = value,
            other => fail(&format!("unknown option {other}")),
        }
    }
    args
}

fn fail(message: &str) -> ! {
    eprintln!("macremote-pathtest: {message}");
    std::process::exit(2);
}

fn options(args: &Args) -> Options {
    let mut options = Options::default();
    options.tuning.algorithm = Algorithm::parse(&args.cc).unwrap_or_else(|| fail("--cc: ceiling, cubic or bbr"));
    options.tuning.max_pacing_bps = args.pace.max(1) * 1_000_000;
    options.tuning.send_window_bytes = args.window * 1024;
    if !args.stun.is_empty() {
        options.path.stun_servers = macremote_transport::parse_stun_servers(&args.stun).unwrap_or_else(|e| fail(&e));
    }
    options
}

fn now_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64)
}

/// The user reads the sign-in address among ssh's own messages.
struct AtTerminal;

impl ssh::Attendant for AtTerminal {
    fn sign_in(&self, _url: &str) {}
    fn signed_in(&self) {}
    fn still_wanted(&self) -> bool {
        true
    }
}

fn main() {
    let args = parse();
    let log = |line: &str| eprintln!("[{}] {line}", args.mode);
    let result = match args.mode.as_str() {
        "answer" => {
            let channel = Channel::new(io::stdin(), io::stdout());
            macremote_transport::answer(channel, &options(&args), &log).and_then(|c| send_frames(c, &args))
        }
        "offer" => {
            let mut command = format!(
                "{} answer --cc {} --pace {} --window {} --mbps {} --fps {} --seconds {} --scene {}",
                args.remote, args.cc, args.pace, args.window, args.mbps, args.fps, args.seconds, args.scene
            );
            if !args.stun.is_empty() {
                command += &format!(" --stun {}", args.stun);
            }
            ssh::open(&args.peer, &command, Arc::new(AtTerminal)).and_then(|(channel, session)| {
                let started = Instant::now();
                let connection = macremote_transport::offer(channel, &options(&args), &log)?;
                log(&format!("connected in {:.1} s", started.elapsed().as_secs_f64()));
                let result = receive_frames(connection, &args);
                std::thread::sleep(Duration::from_millis(500)); // let the peer's report through
                drop(session);
                result
            })
        }
        _ => fail("first argument: offer or answer"),
    };
    if let Err(error) = result {
        fail(&error.to_string());
    }
}

fn send_frames(mut connection: Connection, args: &Args) -> io::Result<()> {
    let interval = Duration::from_secs_f64(1.0 / args.fps as f64);
    let frame_bytes = args.mbps * 1e6 / 8.0 / args.fps as f64;
    let (mut late_max, mut blocked_max, mut blocked_total) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut round_trips = Vec::new();
    // An ordinary sleep in a process started over ssh runs many times too
    // long, which would send the frames in clumps.
    let clock = Clock::new();
    clock.make_current_thread_precise();
    let (started, started_ticks) = (Instant::now(), clock.now());
    for number in 0..args.seconds * args.fps {
        let due = started + interval * number;
        clock.wait_until(started_ticks + clock.ticks(interval * number));
        late_max = late_max.max(Instant::now().saturating_duration_since(due));
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let scene_change = number % (args.fps * 5) == args.fps * 2;
        let scale = if scene_change { args.scene } else { 0.6 + 0.8 * (seed % 1000) as f64 / 1000.0 };
        let mut frame = vec![0u8; (frame_bytes * scale) as usize + HEADER];
        let length = (frame.len() - 4) as u32;
        frame[0..4].copy_from_slice(&length.to_be_bytes());
        frame[4..8].copy_from_slice(&number.to_be_bytes());
        frame[8..16].copy_from_slice(&now_us().to_be_bytes());
        let writing = Instant::now();
        connection.writer.write_all(&frame)?;
        blocked_max = blocked_max.max(writing.elapsed());
        blocked_total += writing.elapsed();
        round_trips.push(connection.handle.report().rtt);
    }
    round_trips.sort();
    connection.writer.write_all(&[0, 0, 0, 12, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 0])?;
    let mut rest = [0u8; 1];
    let _ = connection.reader.read(&mut rest); // the receiver closes when it has everything
    let report = connection.handle.report();
    eprintln!(
        "[answer] sent {} packets, lost {} ({:.2}%), {} congestion events, median rtt {:.1} ms, pacing {:.0} Mbps, mtu {} | \
         sender late max {:.1} ms | write blocked max {:.0} ms, total {:.0} ms",
        report.sent_packets,
        report.lost_packets,
        100.0 * report.lost_packets as f64 / report.sent_packets.max(1) as f64,
        report.congestion_events,
        round_trips.get(round_trips.len() / 2).map_or(0.0, |rtt| rtt.as_secs_f64() * 1e3),
        report.pacing_bps as f64 / 1e6,
        report.mtu,
        late_max.as_secs_f64() * 1e3,
        blocked_max.as_secs_f64() * 1e3,
        blocked_total.as_secs_f64() * 1e3,
    );
    Ok(())
}

fn receive_frames(mut connection: Connection, args: &Args) -> io::Result<()> {
    let mut raw: Vec<(f64, i64, usize)> = Vec::new(); // seconds since first frame, arrival - send (us), bytes
    let mut first = None;
    loop {
        let mut header = [0u8; HEADER];
        connection.reader.read_exact(&mut header)?;
        let length = u32::from_be_bytes(header[0..4].try_into().unwrap()) as usize;
        if u32::from_be_bytes(header[4..8].try_into().unwrap()) == END {
            break;
        }
        let mut body = vec![0u8; length + 4 - HEADER];
        connection.reader.read_exact(&mut body)?;
        let sent = u64::from_be_bytes(header[8..16].try_into().unwrap());
        let at = first.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
        raw.push((at, now_us() as i64 - sent as i64, length + 4));
    }
    connection.handle.close();
    let base = raw.iter().map(|r| r.1).min().unwrap_or(0);
    let delays: Vec<(f64, f64)> = raw.iter().map(|r| (r.0, (r.1 - base) as f64 / 1e3)).collect();
    let bytes: usize = raw.iter().map(|r| r.2).sum();
    println!(
        "{} {} Mbps x {} s at {} fps, pace {} Mbps, window {} kB: {} frames, {:.2} Mbps received",
        args.cc,
        args.mbps,
        args.seconds,
        args.fps,
        args.pace,
        args.window,
        raw.len(),
        bytes as f64 * 8.0 / args.seconds as f64 / 1e6,
    );
    println!("  frame delay ms  {}", summary(delays.iter().map(|d| d.1).collect()));
    for start in (0..args.seconds).step_by(5) {
        let slice = delays.iter().filter(|d| d.0 >= start as f64 && d.0 < start as f64 + 5.0).map(|d| d.1).collect();
        println!("  {start:>3}-{:<3} s      {}", start + 5, summary(slice));
    }
    Ok(())
}

fn summary(mut values: Vec<f64>) -> String {
    if values.is_empty() {
        return "no frames".into();
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let at = |fraction: f64| values[((values.len() - 1) as f64 * fraction) as usize];
    let late = |limit: f64| values.iter().filter(|v| **v > limit).count();
    format!(
        "p50 {:>6.1}  p95 {:>6.1}  p99 {:>6.1}  max {:>6.1} | over 50 ms: {:>3}, over 100 ms: {:>3} of {}",
        at(0.5),
        at(0.95),
        at(0.99),
        at(1.0),
        late(50.0),
        late(100.0),
        values.len()
    )
}
