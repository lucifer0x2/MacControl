//! Cutting frames, and what does not read as a fragment.

use super::*;

fn info(kind: FrameKind) -> FrameInfo {
    let chain = if kind == FrameKind::Delta { 4 } else { 9 };
    FrameInfo { number: 9, chain, capture_us: 1_234_567, kind, confirm: true }
}

#[test]
fn a_frame_is_cut_and_every_fragment_reads_back() {
    let body: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
    for kind in [FrameKind::Key, FrameKind::Recovery, FrameKind::Delta] {
        let datagrams = split(&info(kind), &body, 1022);
        assert_eq!(datagrams.len(), 3);
        let mut joined: Vec<u8> = Vec::new();
        for (index, datagram) in datagrams.iter().enumerate() {
            assert!(datagram.len() <= 1022);
            let fragment = parse(datagram).unwrap();
            assert_eq!((fragment.info, fragment.index, fragment.count), (info(kind), index as u16, 3));
            joined.extend(fragment.payload);
        }
        assert_eq!(joined, body);
    }
}

#[test]
fn a_views_fragments_keep_to_the_limit_with_their_prefix() {
    let body: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
    let key = ViewKey { view: 3, generation: 70_000 };
    for max_datagram in [1200, 1000 + 6 + FRAGMENT_HEADER_LEN, 3] {
        let datagrams = split_in_view(key, &info(FrameKind::Key), &body, max_datagram);
        assert!(datagrams.iter().all(|d| d.len() <= max_datagram.max(6 + SMALLEST_DATAGRAM)));
        let mut joined: Vec<u8> = Vec::new();
        for datagram in &datagrams {
            let (whose, rest) = ViewKey::split_prefix(datagram).unwrap();
            assert_eq!(whose, key);
            joined.extend(parse(rest).unwrap().payload);
        }
        assert_eq!(joined, body);
    }
    // The prefix takes its six bytes from the body's share, and nothing else changes.
    let plain = split(&info(FrameKind::Key), &body, 1000);
    let prefixed = split_in_view(key, &info(FrameKind::Key), &body, 1006);
    assert!(prefixed.iter().zip(&plain).all(|(a, b)| a[6..] == b[..]) && prefixed.len() == plain.len());
}

#[test]
fn an_empty_frame_is_one_empty_fragment() {
    let plain = FrameInfo { confirm: false, ..info(FrameKind::Delta) };
    let datagrams = split(&plain, &[], 1200);
    assert_eq!(datagrams.len(), 1);
    let fragment = parse(&datagrams[0]).unwrap();
    assert_eq!((fragment.count, fragment.payload.len(), fragment.info), (1, 0, plain));
}

#[test]
fn a_frame_that_fills_its_fragments_exactly_gets_no_empty_one() {
    let datagrams = split(&info(FrameKind::Delta), &[7; 2000], 1000 + FRAGMENT_HEADER_LEN);
    assert_eq!(datagrams.len(), 2);
    assert!(datagrams.iter().all(|d| d.len() == 1000 + FRAGMENT_HEADER_LEN));
}

#[test]
fn a_tiny_limit_still_makes_progress_and_a_huge_frame_is_refused() {
    assert_eq!(split(&info(FrameKind::Delta), &[1; 640], 3).len(), 10);
    assert!(split(&info(FrameKind::Delta), &vec![0; 64 * 70_000], 3).is_empty());
}

#[test]
fn malformed_datagrams_are_rejected() {
    let good = split(&info(FrameKind::Delta), &[1, 2, 3], 1200).remove(0);
    assert_eq!(parse(&[]), Err(DecodeError::Empty));
    assert_eq!(parse(&[9, 1]), Err(DecodeError::UnknownType(9)));
    for cut in 1..FRAGMENT_HEADER_LEN {
        assert_eq!(parse(&good[..cut]), Err(DecodeError::Truncated));
    }
    let change = |at: usize, to: u8| {
        let mut bad = good.clone();
        bad[at] = to;
        parse(&bad).map(|_| ())
    };
    assert_eq!(change(17, FLAG_KEY | FLAG_RECOVERY), Err(DecodeError::BadValue("frame kind")));
    assert_eq!(change(17, 0x80), Err(DecodeError::BadValue("frame flags")));
    assert_eq!(change(19, 1), Err(DecodeError::BadValue("fragment index")));
    // A delta frame cannot start its own chain, a key frame cannot build on another.
    assert_eq!(change(8, 9), Err(DecodeError::BadValue("chain start")));
    assert_eq!(change(17, FLAG_KEY), Err(DecodeError::BadValue("chain start")));
}

#[test]
fn a_key_frame_carries_its_configuration() {
    let config = Message::VideoConfig { width: 8, height: 6, fps: 30, parameter_sets: vec![vec![1, 2], vec![3]] };
    let body = key_body(&config, &[9, 9, 9]);
    assert_eq!(split_key_body(&body), Ok((config, &[9u8, 9, 9][..])));
    assert!(split_key_body(&body[..5]).is_err());
    let wrong = key_body(&Message::RequestKeyframe, &[1]);
    assert_eq!(split_key_body(&wrong), Err(DecodeError::BadValue("key frame configuration")));
}
