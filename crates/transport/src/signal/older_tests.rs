//! Offers and answers between this version and the last one without views,
//! v0.2.1: its lines as it wrote them, and its way of reading them.

use super::*;

const NONCE: &str = "000102030405060708090a0b0c0d0e0f";
const SECRET: &str = "a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf";

const OLD_OFFER: &str = "offer v=1 nonce=000102030405060708090a0b0c0d0e0f \
    token=a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf";
const OLD_ANSWER: &str = "answer v=1 cert=a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebf";

fn offer(views: bool) -> Signal {
    Signal::Offer { version: 1, nonce: from_hex(NONCE).unwrap(), token: from_hex(SECRET).unwrap(), views }
}

fn answer(views: bool) -> Signal {
    Signal::Answer { version: 1, fingerprint: from_hex(SECRET).unwrap(), views }
}

#[derive(Debug, PartialEq, Eq)]
enum OldSignal {
    Offer { version: u32, nonce: Nonce, token: [u8; TOKEN_LEN] },
    Answer { version: u32, fingerprint: [u8; FINGERPRINT_LEN] },
}

/// `Signal::decode` as it was in v0.2.1, without the messages that are the same.
fn old_decode(line: &str) -> Option<OldSignal> {
    let line = line.trim();
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let field =
        |key: &str| rest.split(' ').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v));
    Some(match verb {
        "offer" => OldSignal::Offer {
            version: field("v")?.parse().ok()?,
            nonce: from_hex(field("nonce")?)?,
            token: from_hex(field("token")?)?,
        },
        "answer" => OldSignal::Answer { version: field("v")?.parse().ok()?, fingerprint: from_hex(field("cert")?)? },
        _ => return None,
    })
}

#[test]
fn an_older_viewers_offer_and_an_older_hosts_answer_have_no_views() {
    assert_eq!(Signal::decode(OLD_OFFER), Some(offer(false)));
    assert_eq!(Signal::decode(OLD_ANSWER), Some(answer(false)));
}

#[test]
fn an_older_version_reads_our_lines_with_and_without_views() {
    for views in [false, true] {
        let read = old_decode(&offer(views).encode());
        let (nonce, token) = (from_hex(NONCE).unwrap(), from_hex(SECRET).unwrap());
        assert_eq!(read, Some(OldSignal::Offer { version: 1, nonce, token }));
        let read = old_decode(&answer(views).encode());
        assert_eq!(read, Some(OldSignal::Answer { version: 1, fingerprint: token }));
    }
}

#[test]
fn without_views_our_lines_are_the_old_ones_byte_for_byte() {
    assert_eq!(offer(false).encode(), OLD_OFFER);
    assert_eq!(answer(false).encode(), OLD_ANSWER);
    assert_eq!(offer(true).encode(), format!("{OLD_OFFER} views=1"));
    assert_eq!(answer(true).encode(), format!("{OLD_ANSWER} views=1"));
}

#[test]
fn only_a_number_above_0_is_a_yes_and_other_fields_are_still_ignored() {
    for (field, views) in
        [("views=1", true), ("views=2", true), ("views=0", false), ("views=", false), ("views=yes", false)]
    {
        assert_eq!(Signal::decode(&format!("{OLD_OFFER} {field}")), Some(offer(views)), "{field}");
        assert_eq!(Signal::decode(&format!("{OLD_ANSWER} tea=green {field} x")), Some(answer(views)), "{field}");
    }
}
