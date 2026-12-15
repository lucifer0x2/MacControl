use super::*;
use crate::display::ShowError;
use crate::helper::Cover;
use macremote_proto::{
    AppIcon, Control, Name, ScrollPhase, Size, StopReason, ViewKey, ViewOnly, WindowEvent, WindowInput, WindowState,
};

const KEY: ViewKey = ViewKey { view: 3, generation: 9 };

fn size(width: u32, height: u32) -> Size {
    Size::new(width, height).unwrap()
}

/// The start of a PNG of 16 × 16 pixels, as far as the protocol looks at it.
fn icon() -> AppIcon {
    let header = [0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 16, 0, 0, 0, 16, 8, 6, 0, 0, 0, 1, 2, 3, 4];
    AppIcon::new([b"\x89PNG\r\n\x1a\n".as_slice(), &header].concat()).unwrap()
}

fn to_window() -> Vec<ToWindow> {
    let control = Control::ViewOnly(ViewOnly::Dialog);
    let state = WindowState {
        geometry: 2,
        points: size(800, 600),
        pixels: size(1600, 1200),
        first_frame: 7,
        control,
        resize: Some(4),
    };
    let behind = WindowState { control: Control::ViewOnly(ViewOnly::Behind), resize: None, ..state };
    let mut all = vec![
        ToWindow::Who { title: Name::new("Bản nháp"), app: Name::new("TextEdit"), host: Name::new("studio") },
        ToWindow::Title(Name::new("")),
        ToWindow::Icon(icon()),
        ToWindow::State(KEY, state),
        ToWindow::State(KEY, behind),
        ToWindow::Await(KEY),
        ToWindow::Configure { question: 1, parameter_sets: vec![vec![1, 2], vec![], vec![3]] },
        ToWindow::Show { question: u32::MAX, label: Some((KEY, 5)), capture_us: 1 << 40, data: vec![9; 3000] },
        ToWindow::Show { question: 2, label: None, capture_us: 0, data: vec![] },
        ToWindow::Clear,
        ToWindow::Cover(Cover::Paused),
        ToWindow::Cover(Cover::ConnectionLost),
    ];
    let reasons = [
        StopReason::Asked,
        StopReason::SourceClosed,
        StopReason::Locked,
        StopReason::NotAvailable,
        StopReason::NoPermission,
        StopReason::CaptureFailed,
        StopReason::EncoderFailed,
    ];
    all.extend(reasons.map(|reason| ToWindow::Cover(Cover::Stopped(reason))));
    all
}

fn from_window() -> Vec<FromWindow> {
    let input = |event| FromWindow::Input(KEY, WindowInput { geometry: 2, event });
    let mut all = vec![
        FromWindow::Opened,
        FromWindow::Covers { width: 2560, height: 1440 },
        FromWindow::Focus(true),
        FromWindow::Focus(false),
        FromWindow::Closed,
        input(WindowEvent::Key { code: 12, down: true, flags: 1 << 20 }),
        input(WindowEvent::Pointer { x: 0.25, y: 1.0, buttons: 1, clicks: 2 }),
        input(WindowEvent::Scroll { x: 0.5, y: 0.5, dx: -1.0, dy: 3.5, precise: true, phase: ScrollPhase::Began }),
        FromWindow::Resize { key: KEY, request: 4, points: size(640, 480) },
    ];
    let outcomes = [
        Ok(()),
        Err(ShowError::NoFormat),
        Err(ShowError::RendererFailed),
        Err(ShowError::CoreMedia(-12_345)),
        Err(ShowError::NoAnswer),
    ];
    all.extend(outcomes.map(|outcome| FromWindow::Answer { question: 77, outcome }));
    all
}

fn arrive_as_sent<M: Wire + PartialEq>(messages: Vec<M>) {
    let wire: Vec<u8> = messages.iter().flat_map(Wire::encode).collect();
    let mut wire = wire.as_slice();
    for (at, message) in messages.iter().enumerate() {
        assert!(M::read(&mut wire).unwrap() == *message, "message {at}");
    }
    assert_eq!(M::read(&mut wire).err().unwrap().kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn everything_arrives_as_it_was_said() {
    arrive_as_sent(to_window());
    arrive_as_sent(from_window());
}

/// Cut short or with something behind it, whatever the message. What a frame
/// holds has no length of its own, so there anything that has the fields is one.
fn is_read_strictly<M: Wire>(messages: Vec<M>, open_ended: fn(&M) -> bool) {
    for (at, message) in messages.iter().enumerate() {
        let wire = message.encode();
        let body = &wire[5..];
        if open_ended(message) {
            continue;
        }
        for cut in 0..body.len() {
            assert!(M::take(wire[4], &body[..cut]).is_err(), "message {at} cut to {cut}");
        }
        assert!(M::take(wire[4], &[body, &[0]].concat()).is_err(), "message {at} with a byte behind it");
    }
}

#[test]
fn nothing_is_read_that_is_too_short_or_too_long() {
    // An icon's bytes have no length either; the protocol checks their start.
    is_read_strictly(to_window(), |message| matches!(message, ToWindow::Show { .. } | ToWindow::Icon(..)));
    is_read_strictly(from_window(), |_| false);
    assert!(ToWindow::take(6, &[0; 12]).is_err(), "a frame without its time");
}

fn refuses_absurd_lengths<M: Wire>() {
    for length in [0, M::LIMIT as u32 + 1, u32::MAX] {
        let error = M::read(&mut length.to_be_bytes().as_slice()).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{length}");
    }
}

#[test]
fn a_length_beyond_the_limit_is_refused_before_anything_is_read() {
    refuses_absurd_lengths::<ToWindow>();
    refuses_absurd_lengths::<FromWindow>();
}

#[test]
fn what_means_nothing_is_refused() {
    for kind in [0, 10, 255] {
        assert!(ToWindow::take(kind, &[]).is_err());
        assert!(FromWindow::take(kind, &[]).is_err());
    }
    assert!(ToWindow::take(4, &[9]).is_err(), "no such cover");
    assert!(ToWindow::take(5, &[0, 0, 0, 1, 17]).is_err(), "too many parameter sets");
    assert!(ToWindow::take(5, &[0, 0, 0, 1, 1, 255, 255, 255, 255]).is_err(), "a set longer than the message");
    assert!(ToWindow::take(2, &[0, 2, 0xff, 0xfe]).is_err(), "a title that is no text");
    assert!(FromWindow::take(4, &[2]).is_err(), "neither in focus nor out of it");
    assert!(FromWindow::take(2, &[0, 0, 0, 1, 5, 0, 0, 0, 0]).is_err(), "no such answer");
}

#[test]
fn each_side_takes_only_what_is_for_it() {
    let input = WindowInput { geometry: 1, event: WindowEvent::Key { code: 1, down: true, flags: 0 } };
    let input = Message::WindowInput(input).in_view(KEY).encode();
    assert!(FromWindow::take(6, &input[4..]).is_ok());
    assert!(ToWindow::take(9, &input[4..]).is_err());
    for other in [Message::RequestKeyframe.in_view(KEY), Message::RequestKeyframe, Message::StopView(KEY)] {
        let other = other.encode();
        assert!(FromWindow::take(6, &other[4..]).is_err() && ToWindow::take(9, &other[4..]).is_err());
    }
}
