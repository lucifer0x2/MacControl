use super::*;
use crate::message::{buttons, Feedback, InputEvent, MaxRes, NoClipboard, MAX_CLIPBOARD_LEN};

fn samples() -> Vec<Message> {
    vec![
        Message::Hello { version: 1, width: 3024, height: 1964, locked: true },
        Message::VideoConfig {
            width: 1664,
            height: 1080,
            fps: 60,
            parameter_sets: vec![vec![0x40, 1, 2], vec![0x42; 40], vec![0x44, 9]],
        },
        Message::VideoConfig { width: 2, height: 2, fps: 15, parameter_sets: vec![] },
        Message::VideoFrame { number: 7, capture_us: u64::MAX - 3, keyframe: true, data: vec![0, 0, 0, 1, 0x26] },
        Message::VideoFrame { number: u32::MAX, capture_us: 0, keyframe: false, data: vec![] },
        Message::State { locked: false, bitrate_bps: 12_000_000 },
        Message::Input(InputEvent::Key { code: 0x24, down: true, flags: 0x0012_0000 }),
        Message::Input(InputEvent::Pointer { x: 0.25, y: 1.0, buttons: buttons::LEFT | buttons::RIGHT, clicks: 2 }),
        Message::Input(InputEvent::Scroll { dx: -3.5, dy: 120.0, precise: true }),
        Message::MaxResolution { cap: MaxRes::P1080, view_width: 3024, view_height: 1964 },
        Message::Feedback(Feedback {
            frames: 15,
            delay_p50_ms: 4,
            delay_p95_ms: 90,
            delay_max_ms: 400,
            bytes: 750_000,
            lost: 2,
            repaired: 7,
        }),
        Message::RequestKeyframe,
        Message::Resend { frame: 9, fragments: vec![0, 3, 700] },
        Message::Resend { frame: u32::MAX, fragments: vec![] },
        Message::Recover { from: 41 },
        Message::Confirm { frame: 40 },
        Message::RequestClipboard,
        Message::WatchClipboard { on: true },
        Message::ClipboardComing,
        Message::Pause { lock_screen: true },
        Message::Paused { first_frame: 70_000, clipboard_sent: 3, locked: false, lock_failed: true },
        Message::Resume,
        Message::Resumed { locked: true },
        Message::NoClipboard(NoClipboard::Nothing),
        Message::NoClipboard(NoClipboard::TooLong),
        Message::NoClipboard(NoClipboard::Denied),
        Message::Clipboard { text: "chào\n🙂".into() },
    ]
}

#[test]
fn every_message_round_trips() {
    for msg in samples() {
        let frame = msg.encode();
        let len = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 4, "length prefix of {msg:?}");
        assert_eq!(Message::decode(&frame[4..]).as_ref(), Ok(&msg));
    }
}

#[test]
fn every_max_res_round_trips() {
    for cap in MaxRes::ALL {
        let msg = Message::MaxResolution { cap, view_width: 1, view_height: 2 };
        assert_eq!(Message::decode(&msg.encode()[4..]), Ok(msg));
    }
}

#[test]
fn truncated_messages_are_rejected() {
    for msg in samples() {
        let frame = msg.encode();
        let payload = &frame[4..];
        // A video frame's data and the clipboard's text run to the end, so
        // only what comes before them can be cut.
        let fixed = match msg {
            Message::VideoFrame { .. } => 14,
            Message::Clipboard { .. } => 1,
            // Cut between two fragment numbers it is a shorter, still valid list
            // only if the count is cut too; the count is checked, so all cuts fail.
            _ => payload.len(),
        };
        for cut in 1..fixed {
            assert!(Message::decode(&payload[..cut]).is_err(), "{msg:?} cut to {cut} bytes");
        }
    }
}

#[test]
fn empty_and_unknown_types_are_rejected() {
    assert_eq!(Message::decode(&[]), Err(DecodeError::Empty));
    assert_eq!(Message::decode(&[200, 1, 2]), Err(DecodeError::UnknownType(200)));
}

#[test]
fn trailing_bytes_are_rejected() {
    let mut frame = Message::RequestKeyframe.encode();
    frame.push(0);
    assert_eq!(Message::decode(&frame[4..]), Err(DecodeError::TrailingBytes(1)));
}

#[test]
fn bad_field_values_are_rejected() {
    let mut frame = Message::State { locked: true, bitrate_bps: 1 }.encode();
    frame[5] = 2;
    assert_eq!(Message::decode(&frame[4..]), Err(DecodeError::BadValue("locked")));

    let mut frame = Message::MaxResolution { cap: MaxRes::Auto, view_width: 0, view_height: 0 }.encode();
    frame[5] = 9;
    assert_eq!(Message::decode(&frame[4..]), Err(DecodeError::BadValue("max resolution")));

    let nan = Message::Input(InputEvent::Pointer { x: f32::NAN, y: 0.0, buttons: 0, clicks: 0 });
    assert_eq!(Message::decode(&nan.encode()[4..]), Err(DecodeError::BadValue("pointer x")));

    assert_eq!(Message::decode(&[16, 7]), Err(DecodeError::BadValue("input kind")));
    assert_eq!(Message::decode(&[5, 3]), Err(DecodeError::BadValue("no clipboard")));
    assert_eq!(Message::decode(&[32, b'a', 0xff]), Err(DecodeError::BadValue("clipboard text")));
}

#[test]
fn a_clipboard_longer_than_the_limit_is_refused() {
    let longest = Message::Clipboard { text: "a".repeat(MAX_CLIPBOARD_LEN) };
    assert_eq!(Message::decode(&longest.encode()[4..]), Ok(longest));
    let too_long = Message::Clipboard { text: "a".repeat(MAX_CLIPBOARD_LEN + 1) };
    assert_eq!(Message::decode(&too_long.encode()[4..]), Err(DecodeError::BadValue("clipboard length")));
}

#[test]
fn max_res_labels_and_caps() {
    let labels: Vec<_> = MaxRes::ALL.iter().map(|m| m.label()).collect();
    assert_eq!(labels, ["Auto", "Native", "1440p", "1080p", "720p"]);
    assert_eq!(MaxRes::Auto.height_cap(), None);
    assert_eq!(MaxRes::Native.height_cap(), None);
    assert_eq!(MaxRes::P1440.height_cap(), Some(1440));
    assert_eq!(MaxRes::P720.height_cap(), Some(720));
    assert_eq!(MaxRes::default(), MaxRes::Auto);
}
