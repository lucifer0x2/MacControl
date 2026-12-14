//! The punch exchange on loopback, where every guess can be made to hit or miss.

use super::*;
use std::net::Ipv4Addr;

const NONCE: Nonce = [3; 16];
const LOCALHOST: Ipv4Addr = Ipv4Addr::LOCALHOST;

fn local_socket() -> UdpSocket {
    UdpSocket::bind((LOCALHOST, 0)).unwrap()
}

fn port_of(socket: &UdpSocket) -> u16 {
    socket.local_addr().unwrap().port()
}

fn v4(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(LOCALHOST, port)
}

/// A port with nothing behind it.
fn dead_port() -> u16 {
    port_of(&local_socket())
}

#[test]
fn the_prober_finds_the_one_open_socket_among_wrong_guesses() {
    let prober = local_socket();
    let sockets: Vec<UdpSocket> = (0..4).map(|_| local_socket()).collect();
    let hit = port_of(&sockets[2]);
    let opener = Opener { sockets };
    opener.open(&NONCE, v4(port_of(&prober)));

    let waiting = std::thread::spawn(move || opener.wait(&NONCE, LOCALHOST, Duration::from_secs(5)));
    let plan = ProbePlan {
        targets: vec![v4(dead_port()), v4(dead_port()), v4(hit), v4(dead_port())],
        gap: Duration::from_millis(2),
        linger: Duration::from_secs(2),
    };
    let peer = probe(&prober, &NONCE, &plan).unwrap();
    assert_eq!(peer, SocketAddr::V4(v4(hit)));

    let (socket, seen) = waiting.join().unwrap().unwrap();
    assert_eq!(port_of(&socket), hit);
    assert_eq!(seen, prober.local_addr().unwrap());

    // The pair now carries traffic both ways; the opener's `Open` packets
    // are still queued on the prober and must not be mistaken for it.
    socket.send_to(b"down", seen).unwrap();
    prober.send_to(b"up", peer).unwrap();
    let mut buffer = [0u8; 64];
    prober.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    loop {
        let (len, _) = prober.recv_from(&mut buffer).unwrap();
        if Packet::decode(&buffer[..len], &NONCE).is_none() {
            assert_eq!(&buffer[..len], b"down");
            break;
        }
    }
    socket.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
    loop {
        let (len, _) = socket.recv_from(&mut buffer).unwrap();
        if Packet::decode(&buffer[..len], &NONCE).is_none() {
            assert_eq!(&buffer[..len], b"up");
            break;
        }
    }
}

#[test]
fn a_single_known_socket_works_the_same_way() {
    let prober = local_socket();
    let main = local_socket();
    let known = port_of(&main);
    let opener = Opener::single(main);
    opener.open(&NONCE, v4(port_of(&prober)));
    let waiting = std::thread::spawn(move || opener.wait(&NONCE, LOCALHOST, Duration::from_secs(5)));
    let plan =
        ProbePlan { targets: vec![v4(known); 5], gap: Duration::from_millis(50), linger: Duration::from_secs(1) };
    assert_eq!(probe(&prober, &NONCE, &plan).unwrap().port(), known);
    assert_eq!(port_of(&waiting.join().unwrap().unwrap().0), known);
}

#[test]
fn probes_that_all_miss_time_out_on_both_sides() {
    let prober = local_socket();
    let opener = Opener::bind(3).unwrap();
    let waiting = std::thread::spawn(move || opener.wait(&NONCE, LOCALHOST, Duration::from_millis(300)));
    let plan = ProbePlan {
        targets: vec![v4(dead_port()), v4(dead_port())],
        gap: Duration::from_millis(1),
        linger: Duration::from_millis(100),
    };
    assert_eq!(probe(&prober, &NONCE, &plan).unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(waiting.join().unwrap().unwrap_err().kind(), io::ErrorKind::TimedOut);
}

#[test]
fn another_sessions_probes_are_not_answered() {
    let prober = local_socket();
    let main = local_socket();
    let known = port_of(&main);
    let waiting =
        std::thread::spawn(move || Opener::single(main).wait(&[4; 16], LOCALHOST, Duration::from_millis(300)));
    let plan =
        ProbePlan { targets: vec![v4(known); 3], gap: Duration::from_millis(10), linger: Duration::from_millis(150) };
    assert!(probe(&prober, &NONCE, &plan).is_err());
    assert!(waiting.join().unwrap().is_err());
}
