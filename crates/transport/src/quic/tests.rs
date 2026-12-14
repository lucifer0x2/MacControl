//! Host and viewer ends of QUIC on two loopback sockets.

use super::*;
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::thread::JoinHandle;

pub(super) const TOKEN: Token = [5; 32];

pub(super) fn socket() -> UdpSocket {
    UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap()
}

/// Starts a host; returns where it listens, its fingerprint and its thread.
pub(super) fn host(token: Token) -> (SocketAddr, Fingerprint, JoinHandle<io::Result<Connection>>) {
    let socket = socket();
    let address = socket.local_addr().unwrap();
    let identity = Identity::generate().unwrap();
    let fingerprint = identity.fingerprint();
    let thread = std::thread::spawn(move || serve(socket, identity, token, Tuning::default(), || Ok(())));
    (address, fingerprint, thread)
}

/// Both ends of a connection, the host's first.
pub(super) fn pair() -> (Connection, Connection) {
    let (address, fingerprint, hosting) = host(TOKEN);
    let viewer = dial(socket(), address, fingerprint, TOKEN, Tuning::default()).unwrap();
    (hosting.join().unwrap().unwrap(), viewer)
}

#[test]
fn bytes_flow_both_ways_and_close_ends_the_other_side() {
    let (address, fingerprint, hosting) = host(TOKEN);
    let mut viewer = dial(socket(), address, fingerprint, TOKEN, Tuning::default()).unwrap();
    let mut host = hosting.join().unwrap().unwrap();
    assert_eq!(host.handle.peer().port(), viewer_port(&viewer));

    // Larger than the send window, so the writer has to wait for the reader.
    let video: Vec<u8> = (0..1_000_000u32).map(|i| i as u8).collect();
    let sending = {
        let video = video.clone();
        std::thread::spawn(move || {
            host.writer.write_all(&video).unwrap();
            host
        })
    };
    let mut received = vec![0u8; video.len()];
    viewer.reader.read_exact(&mut received).unwrap();
    assert!(received == video);
    let mut host = sending.join().unwrap();

    viewer.writer.write_all(b"input").unwrap();
    let mut input = [0u8; 5];
    host.reader.read_exact(&mut input).unwrap();
    assert_eq!(&input, b"input");

    let report = host.handle.report();
    assert!(report.sent_bytes > 1_000_000 && report.sent_packets > 700, "{report:?}");
    assert!(!host.handle.is_closed());

    viewer.handle.close();
    assert_eq!(host.reader.read(&mut input).unwrap(), 0, "a closed connection reads as end of stream");
    assert!(host.handle.is_closed());
    assert!(host.writer.write_all(&[0u8; 1024]).is_err());
}

fn viewer_port(viewer: &Connection) -> u16 {
    viewer.handle.local_port()
}

#[test]
fn a_viewer_with_the_wrong_token_is_turned_away_and_the_right_one_still_gets_in() {
    let (address, fingerprint, hosting) = host(TOKEN);
    let mut intruder = dial(socket(), address, fingerprint, [6; 32], Tuning::default()).unwrap();
    let mut byte = [0u8; 1];
    // The host closes the connection without sending anything on it.
    assert!(matches!(intruder.reader.read(&mut byte), Ok(0) | Err(_)));

    let mut viewer = dial(socket(), address, fingerprint, TOKEN, Tuning::default()).unwrap();
    let mut host = hosting.join().unwrap().unwrap();
    host.writer.write_all(b"x").unwrap();
    viewer.reader.read_exact(&mut byte).unwrap();
    assert_eq!(&byte, b"x");
}

#[test]
fn a_host_with_another_certificate_is_not_trusted() {
    let (address, _real, _hosting) = host(TOKEN);
    let other = Identity::generate().unwrap().fingerprint();
    let error = dial(socket(), address, other, TOKEN, Tuning::default()).err().expect("the handshake must fail");
    assert!(error.to_string().to_lowercase().contains("certificate"), "{error}");
}

#[test]
fn datagrams_flow_next_to_the_stream_and_end_with_the_connection() {
    let (address, fingerprint, hosting) = host(TOKEN);
    let viewer = dial(socket(), address, fingerprint, TOKEN, Tuning::default()).unwrap();
    let host = hosting.join().unwrap().unwrap();
    let limit = host.datagrams.max_len();
    assert!((1_000..1_500).contains(&limit), "a datagram of {limit} bytes");

    // Far more than the send buffer holds, so sending has to wait for the pacer.
    let count = 400usize;
    let sending = {
        let datagrams = host.datagrams.clone();
        std::thread::spawn(move || {
            for index in 0..count {
                let mut datagram = vec![index as u8; limit];
                datagram[..4].copy_from_slice(&(index as u32).to_be_bytes());
                datagrams.send(datagram).unwrap();
            }
        })
    };
    let mut seen = Vec::new();
    while seen.len() < count {
        let datagram = viewer.datagrams.receive(Duration::from_secs(5)).unwrap().expect("loopback loses nothing");
        assert_eq!(datagram.len(), limit);
        seen.push(u32::from_be_bytes(datagram[..4].try_into().unwrap()) as usize);
    }
    sending.join().unwrap();
    assert_eq!(seen, (0..count).collect::<Vec<_>>());

    // One that no path could take is dropped, not an error; an empty wait is not one either.
    host.datagrams.send(vec![0; 4_000]).unwrap();
    assert!(viewer.datagrams.receive(Duration::from_millis(50)).unwrap().is_none());

    host.handle.close();
    assert!(viewer.datagrams.receive(Duration::from_secs(5)).is_err());
    assert!(host.datagrams.send(vec![1]).is_err());
}
