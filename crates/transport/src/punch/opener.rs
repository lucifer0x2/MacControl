//! The many-socket side of the punch.

use super::is_transient;
use crate::probe::{Kind, Nonce, Packet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

const OPEN_REPEATS: u32 = 2;
const POLL_MS: libc::c_int = 20;
/// After the first confirm, later copies are still answered for this long, so
/// that losing the first answers does not leave the prober waiting.
const ANSWER_CONFIRMS_FOR: Duration = Duration::from_millis(100);
const CONFIRMED_COPIES: usize = 3;
/// Descriptors left for everything else in the process.
const SPARE_DESCRIPTORS: u64 = 128;
/// `OPEN_MAX` from `sys/syslimits.h`.
const OPEN_MAX: u64 = 10_240;

pub struct Opener {
    pub(super) sockets: Vec<UdpSocket>,
}

impl Opener {
    /// `count` fresh sockets on any port.
    pub fn bind(count: usize) -> io::Result<Opener> {
        raise_descriptor_limit(count as u64 + SPARE_DESCRIPTORS);
        let mut sockets = Vec::with_capacity(count);
        for _ in 0..count {
            sockets.push(UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?);
        }
        Ok(Opener { sockets })
    }

    /// One existing socket, for when its public address is already known.
    pub fn single(socket: UdpSocket) -> Opener {
        Opener { sockets: vec![socket] }
    }

    /// Sends from every socket to the prober's public address. These packets
    /// need not arrive; they make our NAT expect the prober's.
    pub fn open(&self, nonce: &Nonce, prober: SocketAddrV4) {
        for seq in 0..OPEN_REPEATS {
            let packet = Packet { kind: Kind::Open, seq }.encode(nonce);
            for socket in &self.sockets {
                let _ = socket.send_to(&packet, prober);
            }
        }
    }

    /// Answers probes until the prober confirms one socket; returns that
    /// socket and the prober's address as seen from here. The other sockets
    /// are closed.
    pub fn wait(self, nonce: &Nonce, prober_ip: Ipv4Addr, timeout: Duration) -> io::Result<(UdpSocket, SocketAddr)> {
        for socket in &self.sockets {
            socket.set_nonblocking(true)?;
        }
        let mut fds: Vec<libc::pollfd> =
            self.sockets.iter().map(|s| libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        let deadline = Instant::now() + timeout;
        let mut chosen: Option<(usize, SocketAddr, Instant)> = None;
        loop {
            match chosen {
                Some((index, peer, since)) if since.elapsed() >= ANSWER_CONFIRMS_FOR => {
                    let socket = self.sockets.into_iter().nth(index).expect("index of an existing socket");
                    socket.set_nonblocking(false)?;
                    return Ok((socket, peer));
                }
                None if Instant::now() >= deadline => {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no probe reached any socket"));
                }
                _ => {}
            }
            // SAFETY: `fds` is a valid array of `fds.len()` pollfd structures.
            let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, POLL_MS) };
            if ready <= 0 {
                continue; // timeout, or EINTR
            }
            for (index, fd) in fds.iter().enumerate() {
                if fd.revents != 0 {
                    drain(&self.sockets[index], index, nonce, prober_ip, &mut chosen);
                }
            }
        }
    }
}

fn drain(
    socket: &UdpSocket,
    index: usize,
    nonce: &Nonce,
    prober_ip: Ipv4Addr,
    chosen: &mut Option<(usize, SocketAddr, Instant)>,
) {
    let mut buffer = [0u8; 1500];
    loop {
        let (len, from) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
            Err(e) if is_transient(&e) => continue,
            Err(_) => return,
        };
        let Some(packet) = Packet::decode(&buffer[..len], nonce) else { continue };
        if !matches!(from, SocketAddr::V4(v4) if *v4.ip() == prober_ip) {
            continue;
        }
        match packet.kind {
            Kind::Probe => {
                let _ = socket.send_to(&Packet { kind: Kind::Ack, seq: packet.seq }.encode(nonce), from);
            }
            // The first confirm picks the socket; a confirm on another one
            // afterwards is a prober that changed its mind, which ours never does.
            Kind::Confirm if chosen.is_none_or(|(i, _, _)| i == index) => {
                let copies = if chosen.is_none() { CONFIRMED_COPIES } else { 1 };
                for _ in 0..copies {
                    let _ = socket.send_to(&Packet { kind: Kind::Confirmed, seq: packet.seq }.encode(nonce), from);
                }
                chosen.get_or_insert((index, from, Instant::now()));
            }
            _ => {}
        }
    }
}

/// A LaunchAgent starts with 256 descriptors; the punch alone needs that many.
fn raise_descriptor_limit(wanted: u64) {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is a valid rlimit for both calls.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 || limit.rlim_cur >= wanted {
            return;
        }
        // macOS refuses a soft limit above OPEN_MAX even when the hard limit is "infinite".
        limit.rlim_cur = wanted.min(limit.rlim_max).min(OPEN_MAX);
        libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
    }
}
