//! Large data next to the two-way stream, on two loopback sockets.

use super::tests::pair;
use std::io::{ErrorKind, Read, Write};

fn data(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i / 251) as u8).collect()
}

#[test]
fn it_arrives_in_order_either_way_and_ends_with_the_connection() {
    let (mut host, mut viewer) = pair();
    // Many more parts than there may be streams open at once.
    let sent = data(1_500_001);
    let expected = sent.clone();
    let sending = std::thread::spawn(move || {
        viewer.bulk_writer.write_all(&sent[..10]).unwrap();
        viewer.bulk_writer.write_all(&sent[10..]).unwrap();
        viewer
    });
    let mut received = vec![0; expected.len()];
    host.bulk_reader.read_exact(&mut received).unwrap();
    assert!(received == expected);
    let mut viewer = sending.join().unwrap();

    let sending = std::thread::spawn(move || host.bulk_writer.write_all(b"back").map(|()| host).unwrap());
    let mut received = [0; 4];
    viewer.bulk_reader.read_exact(&mut received).unwrap();
    assert_eq!(&received, b"back");

    let mut host = sending.join().unwrap();
    viewer.handle.hang_up(); // does not wait, and the host hears of it all the same
    assert_eq!(host.bulk_reader.read(&mut received).unwrap(), 0);
    assert_eq!(host.reader.read(&mut received).unwrap(), 0);
    assert!(host.bulk_writer.write_all(b"late").is_err());
    assert_eq!(viewer.bulk_reader.read_exact(&mut received).unwrap_err().kind(), ErrorKind::UnexpectedEof);
}

#[test]
fn what_is_written_to_the_stream_meanwhile_does_not_wait_for_it() {
    let (mut host, mut viewer) = pair();
    // More than half a second at the pacing rate.
    let mut writer = viewer.bulk_writer;
    let sending = std::thread::spawn(move || writer.write_all(&data(4_000_000)));
    let mut first = [0; 1];
    host.bulk_reader.read_exact(&mut first).unwrap();
    let mut rest = host.bulk_reader;
    // Given back, as a reader dropped here refuses the last part when its end
    // has not been read, and the writer may hear of that first.
    let taking = std::thread::spawn(move || {
        let taken = std::io::copy(&mut rest.by_ref().take(3_999_999), &mut std::io::sink());
        (taken, rest)
    });
    let mut inputs = 0;
    while !sending.is_finished() {
        viewer.writer.write_all(b"input").unwrap();
        let mut input = [0; 5];
        host.reader.read_exact(&mut input).unwrap();
        inputs += 1;
    }
    // About 280. Were the send window full of the rest, each input would wait
    // for some of it to be acknowledged, and there would be about 50.
    assert!(inputs > 120, "only {inputs} inputs got through meanwhile");
    sending.join().unwrap().unwrap();
    let (taken, _rest) = taking.join().unwrap();
    assert_eq!(taken.unwrap(), 3_999_999);
}
