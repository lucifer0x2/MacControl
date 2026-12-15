//! The messages of a session with views.

use super::*;
use crate::icon::{tests::png, AppIcon, MAX_ICON_LEN};
use crate::message::{Feedback, InputEvent, MaxRes};
use crate::view::{Source, StartView, StopReason, ViewKey};
use crate::window::{
    Control, Name, ScrollPhase, Size, ViewOnly, WindowEvent, WindowHandle, WindowInfo, WindowInput, WindowState,
    MAX_NAME_LEN, MAX_WINDOWS,
};

const DESKTOP: ViewKey = ViewKey { view: 0, generation: 9 };
const WINDOW: ViewKey = ViewKey { view: 0x0102, generation: 0x0304_0506 };

fn size(width: u32, height: u32) -> Size {
    Size::new(width, height).unwrap()
}

fn info(title: &str) -> WindowInfo {
    WindowInfo {
        handle: WindowHandle(u64::MAX - 1),
        app: Name::new("Editor"),
        title: Name::new(title),
        points: size(800, 600),
    }
}

fn state(control: Control, resize: Option<u32>) -> Message {
    Message::WindowState(WindowState {
        geometry: 2,
        points: size(800, 600),
        pixels: size(1600, 1200),
        first_frame: 77,
        control,
        resize,
    })
}

fn pointer(x: f32, buttons: u8) -> Message {
    Message::WindowInput(WindowInput { geometry: 4, event: WindowEvent::Pointer { x, y: -0.5, buttons, clicks: 1 } })
}

fn scroll(x: f32, y: f32) -> Message {
    let event = WindowEvent::Scroll { x, y, dx: -1.0, dy: 2.5, precise: true, phase: ScrollPhase::Changed };
    Message::WindowInput(WindowInput { geometry: 4, event })
}

/// Those that stand by themselves.
fn bare() -> Vec<Message> {
    let start =
        StartView { key: DESKTOP, source: Source::Desktop, cap: MaxRes::P1440, view_width: 3024, view_height: 0 };
    let mut samples = vec![
        Message::StartView(start),
        Message::StartView(StartView { key: WINDOW, source: Source::Window(WindowHandle(7)), ..start }),
        Message::StopView(WINDOW),
        Message::FocusView(None),
        Message::FocusView(Some(WINDOW)),
        Message::ListWindows { request: 3 },
        Message::ViewStarted { key: WINDOW, pixels: size(1600, 1200) },
        Message::Windows { request: 3, locked: true, windows: vec![] },
        Message::Windows { request: 3, locked: false, windows: vec![info("Bản nháp"), info("")] },
    ];
    for reason in [
        StopReason::Asked,
        StopReason::SourceClosed,
        StopReason::Locked,
        StopReason::NotAvailable,
        StopReason::NoPermission,
        StopReason::CaptureFailed,
        StopReason::EncoderFailed,
    ] {
        samples.push(Message::ViewStopped { key: DESKTOP, reason });
    }
    samples
}

/// Those about one view, without it.
fn about_a_window() -> Vec<Message> {
    vec![
        state(Control::Allowed, None),
        state(Control::ViewOnly(ViewOnly::NoPermission), Some(5)),
        state(Control::ViewOnly(ViewOnly::NotIdentified), None),
        state(Control::ViewOnly(ViewOnly::Dialog), None),
        state(Control::ViewOnly(ViewOnly::NotOnScreen), None),
        state(Control::ViewOnly(ViewOnly::Menu), None),
        state(Control::ViewOnly(ViewOnly::Behind), None),
        state(Control::ViewOnly(ViewOnly::Busy), None),
        Message::ResizeWindow { request: 5, points: size(1, 16_384) },
        Message::AppIcon(AppIcon::new(png(128, 128, 50)).unwrap()),
        Message::WindowTitle(Name::new("Bản nháp — đã sửa")),
        Message::WindowTitle(Name::new("")),
        Message::ListMenus { request: 3 },
        Message::PressMenu { request: 4, path: vec![2, 1], title: Name::new("Save") },
        Message::Menus { request: 3, menus: Vec::new() },
        Message::MenuPressed { request: 4, outcome: crate::menu::MenuOutcome::Done },
        Message::WindowInput(WindowInput {
            geometry: 4,
            event: WindowEvent::Key { code: 13, down: true, flags: 1 << 20 },
        }),
        pointer(1.25, 7),
        scroll(0.5, 1.0),
    ]
}

fn about_any_view() -> Vec<Message> {
    vec![
        Message::VideoConfig { width: 8, height: 6, fps: 60, parameter_sets: vec![vec![1, 2], vec![3]] },
        Message::VideoFrame { number: 7, capture_us: 8, keyframe: true, data: vec![0, 0, 0, 1, 0x26] },
        Message::MaxResolution { cap: MaxRes::P1080, view_width: 3024, view_height: 1964 },
        Message::Feedback(Feedback { frames: 15, bytes: 750_000, ..Feedback::default() }),
        Message::RequestKeyframe,
        Message::Resend { frame: 9, fragments: vec![0, 3] },
        Message::Recover { from: 41 },
        Message::Confirm { frame: 40 },
    ]
}

fn decoded(message: &Message) -> Result<Message, DecodeError> {
    Message::decode(&message.encode()[4..])
}

#[test]
fn every_message_of_a_session_with_views_round_trips() {
    let windows = about_a_window().into_iter().chain(about_any_view()).map(|message| message.in_view(WINDOW));
    let desktop = about_any_view().into_iter().map(|message| message.in_view(DESKTOP));
    let typed = Message::Input(InputEvent::Scroll { dx: 1.0, dy: 2.0, precise: false }).in_view(DESKTOP);
    for message in bare().into_iter().chain(windows).chain(desktop).chain([typed]) {
        let frame = message.encode();
        let len = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
        assert_eq!(len, frame.len() - 4, "length prefix of {message:?}");
        assert!(decoded(&message).as_ref() == Ok(&message), "{message:?}");
    }
}

#[test]
fn cut_and_lengthened_messages_are_rejected() {
    let enclosed = about_a_window().into_iter().chain([Message::Confirm { frame: 40 }, Message::RequestKeyframe]);
    for message in bare().into_iter().chain(enclosed.map(|message| message.in_view(WINDOW))) {
        let mut payload = message.encode()[4..].to_vec();
        // An icon runs to the end; that its own start is whole is checked with it.
        let runs_to_the_end =
            matches!(&message, Message::View { message, .. } if matches!(**message, Message::AppIcon(_)));
        let fixed = if runs_to_the_end { 8 + 33 } else { payload.len() };
        for cut in 1..fixed {
            assert!(Message::decode(&payload[..cut]).is_err(), "{message:?} cut to {cut} bytes");
        }
        payload.push(0);
        if !runs_to_the_end {
            assert_eq!(Message::decode(&payload), Err(DecodeError::TrailingBytes(1)), "{message:?}");
        }
    }
}

#[test]
fn the_layout_is_as_documented() {
    let payload = |message: Message| message.encode()[4..].to_vec();
    assert_eq!(payload(Message::StopView(WINDOW)), [29, 1, 2, 3, 4, 5, 6]);
    assert_eq!(payload(Message::FocusView(Some(WINDOW))), [30, 1, 1, 2, 3, 4, 5, 6]);
    assert_eq!(payload(Message::Confirm { frame: 7 }.in_view(WINDOW)), [33, 1, 2, 3, 4, 5, 6, 22, 0, 0, 0, 7]);
    assert_eq!(payload(Message::ViewStopped { key: WINDOW, reason: StopReason::Locked }), [9, 1, 2, 3, 4, 5, 6, 2]);
}

#[test]
fn a_frame_in_a_view_is_the_same_bytes_behind_seven_more() {
    let frame = Message::VideoFrame { number: 7, capture_us: 8, keyframe: true, data: vec![5; 90_000] };
    let plain = frame.encode();
    let Message::VideoFrame { data, .. } = &frame else { unreachable!() };
    let before = data.as_ptr();
    let enclosed = frame.in_view(WINDOW);
    let Message::View { message, .. } = &enclosed else { panic!("not a view") };
    let Message::VideoFrame { data, .. } = &**message else { panic!("not a frame") };
    assert_eq!(data.as_ptr(), before, "moved, not copied");
    assert!(enclosed.encode()[4 + 7..] == plain[4..]);
}

#[test]
fn a_view_holds_only_what_is_about_it() {
    let enclose = |key: ViewKey, message: &Message| {
        let mut payload = vec![T_VIEW];
        payload.extend(key.prefix());
        payload.extend(&message.encode()[4..]);
        Message::decode(&payload)
    };
    let misfit = Err(DecodeError::BadValue("a message that does not fit its view"));
    for message in bare().iter().chain(&[Message::Resume, Message::Clipboard { text: "a".into() }]) {
        assert_eq!(enclose(WINDOW, message), misfit, "{message:?}");
    }
    for message in about_a_window() {
        assert_eq!(enclose(DESKTOP, &message), misfit, "{message:?}");
    }
    let typed = Message::Input(InputEvent::Key { code: 1, down: true, flags: 0 });
    assert_eq!(enclose(WINDOW, &typed), misfit);

    let inner = Message::RequestKeyframe.in_view(WINDOW);
    assert_eq!(enclose(WINDOW, &inner), Err(DecodeError::BadValue("a view inside a view")));
    // However deep, the second one ends it.
    let deep = [T_VIEW, 0, 1, 0, 0, 0, 1].repeat(100_000);
    assert_eq!(Message::decode(&deep), Err(DecodeError::BadValue("a view inside a view")));
    assert_eq!(Message::decode(&[T_VIEW, 0, 1, 0, 0, 0, 1]), Err(DecodeError::Empty));
    assert_eq!(Message::decode(&[T_VIEW, 0, 1, 0, 0, 0, 1, 200]), Err(DecodeError::UnknownType(200)));
}

#[test]
fn a_message_about_a_window_needs_its_view() {
    for message in about_a_window() {
        let error = DecodeError::BadValue("a message about a window outside its view");
        assert_eq!(decoded(&message), Err(error), "{message:?}");
    }
}

#[test]
fn positions_and_distances_have_to_be_finite() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(decoded(&pointer(bad, 0).in_view(WINDOW)), Err(DecodeError::BadValue("pointer x")));
        assert_eq!(decoded(&scroll(bad, 0.0).in_view(WINDOW)), Err(DecodeError::BadValue("scroll x")));
        assert_eq!(decoded(&scroll(0.0, bad).in_view(WINDOW)), Err(DecodeError::BadValue("scroll y")));
        let event = WindowEvent::Scroll { x: 0.0, y: 0.0, dx: 0.0, dy: bad, precise: false, phase: ScrollPhase::None };
        let message = Message::WindowInput(WindowInput { geometry: 0, event }).in_view(WINDOW);
        assert_eq!(decoded(&message), Err(DecodeError::BadValue("scroll dy")));
    }
    assert_eq!(decoded(&pointer(0.0, 8).in_view(WINDOW)), Err(DecodeError::BadValue("pointer buttons")));
}

#[test]
fn a_scroll_is_in_a_known_phase() {
    let message = scroll(0.5, 0.5).in_view(WINDOW);
    let last = message.encode().len() - 5;
    assert_eq!(changed(message, last, 6), Err(DecodeError::BadValue("scroll phase")));
}

/// Changes one byte of a message; `at` counts from its type.
fn changed(message: Message, at: usize, to: u8) -> Result<Message, DecodeError> {
    let mut payload = message.encode()[4..].to_vec();
    payload[at] = to;
    Message::decode(&payload)
}

#[test]
fn unknown_values_are_rejected() {
    let bad = |what| Err(DecodeError::BadValue(what));
    let stopped = Message::ViewStopped { key: WINDOW, reason: StopReason::Asked };
    assert_eq!(changed(stopped, 7, 7), bad("stop reason"));
    assert_eq!(changed(Message::FocusView(None), 1, 2), bad("focus"));
    assert_eq!(changed(state(Control::Allowed, None).in_view(WINDOW), 7 + 17, 8), bad("window control"));
    assert_eq!(changed(state(Control::Allowed, None).in_view(WINDOW), 7 + 18, 2), bad("answered resize"));

    let desktop = bare().remove(0);
    for source in [1, 2] {
        assert_eq!(changed(desktop.clone(), 7, source), bad("view source"), "Desktop is no window");
    }
    let window = bare().remove(1);
    assert_eq!(changed(window, 7, 0), bad("view source"), "only view 0 is Desktop");
    assert_eq!(changed(desktop, 8, 5), bad("max resolution"));
}

#[test]
fn sizes_have_to_make_sense() {
    let resize = |width: u16, height: u16| {
        let mut payload =
            Message::ResizeWindow { request: 1, points: size(1, 1) }.in_view(WINDOW).encode()[4..].to_vec();
        let at = payload.len() - 4;
        payload[at..at + 2].copy_from_slice(&width.to_be_bytes());
        payload[at + 2..].copy_from_slice(&height.to_be_bytes());
        Message::decode(&payload)
    };
    assert!(resize(16_384, 16_384).is_ok());
    for (width, height) in [(0, 600), (800, 0), (16_385, 600), (800, u16::MAX)] {
        assert_eq!(resize(width, height), Err(DecodeError::BadValue("size")), "{width}x{height}");
    }
}

#[test]
fn a_list_is_cut_to_the_limit_and_a_longer_one_refused() {
    let windows = vec![info("a"); MAX_WINDOWS + 5];
    let sent = Message::Windows { request: 1, locked: false, windows };
    let Ok(Message::Windows { windows, .. }) = decoded(&sent) else { panic!("not a list") };
    assert_eq!(windows.len(), MAX_WINDOWS);
    assert_eq!(changed(sent, 6, 201), Err(DecodeError::BadValue("number of windows")));
}

#[test]
fn a_name_that_is_too_long_or_no_text_is_refused() {
    // One window whose title is the last field, given as raw bytes.
    let list = |title: &[u8]| {
        let mut payload =
            Message::Windows { request: 1, locked: false, windows: vec![info("")] }.encode()[4..].to_vec();
        payload.truncate(payload.len() - 2);
        payload.extend((title.len() as u16).to_be_bytes());
        payload.extend(title);
        Message::decode(&payload)
    };
    assert!(list(&[b'a'; MAX_NAME_LEN]).is_ok());
    assert_eq!(list(&[b'a'; MAX_NAME_LEN + 1]), Err(DecodeError::BadValue("name length")));
    assert_eq!(list(&[b'a', 0xff]), Err(DecodeError::BadValue("name")));
    assert_eq!(list(&"ả".as_bytes()[..2]), Err(DecodeError::BadValue("name")), "cut inside a character");
}

#[test]
fn an_icon_is_checked_when_it_arrives() {
    let arrives = |png: &[u8]| {
        let mut payload = vec![T_VIEW];
        payload.extend(WINDOW.prefix());
        payload.push(T_APP_ICON);
        payload.extend(png);
        Message::decode(&payload).map(|_| ())
    };
    assert_eq!(arrives(&png(256, 256, 1000)), Ok(()));
    assert_eq!(arrives(&png(257, 256, 1000)), Err(DecodeError::BadValue("icon size")));
    assert_eq!(arrives(&png(256, 256, MAX_ICON_LEN)), Err(DecodeError::BadValue("icon length")));
    assert_eq!(arrives(b"GIF89a"), Err(DecodeError::BadValue("icon format")));
    assert_eq!(arrives(&[]), Err(DecodeError::BadValue("icon format")));
}
