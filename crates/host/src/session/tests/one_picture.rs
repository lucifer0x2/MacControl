//! A viewer from before there were views against this host: protocol 5, the
//! display from the first moment on, and no envelope.

use super::viewer::{Got, SOLE};
use super::*;
use crate::synthetic::Did;
use macremote_proto::{InputEvent, PROTOCOL_VERSION};

fn begin(mac: SyntheticMac, mode: VideoMode) -> Session {
    Session::begin(mac, Views::Off, options(mode))
}

#[test]
fn the_display_is_captured_at_once_and_nothing_is_said_of_views() {
    for mode in MODES {
        let mut session = begin(mac(), mode);
        let frames = session.viewer.frames(SOLE, 20);
        assert!(frames[0].keyframe && frames[0].number == 0, "{mode:?}");
        assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number && !pair[1].keyframe));
        assert!(frames.iter().all(|frame| frame.mark.unwrap().source == DISPLAY as u16 && frame.size == SCREEN));
        session.viewer.message("a state", |_, message| matches!(message, Message::State { .. }).then_some(()));
        let messages: Vec<_> = session.viewer.log.iter().filter(|got| matches!(got, Got::Message(..))).collect();
        let (width, height) = SCREEN;
        let hello = Message::Hello { version: PROTOCOL_VERSION, width, height, locked: false };
        assert_eq!(messages[0], &Got::Message(None, hello));
        for got in &messages[1..] {
            assert!(matches!(got, Got::Message(None, Message::State { .. })), "{got:?}");
        }
        session.end();
    }
}

#[test]
fn a_pause_is_answered_with_its_counts_and_ends_once_the_capture_runs() {
    for mode in MODES {
        let mut session = begin(mac(), mode);
        for _ in 0..3 {
            session.viewer.frames(SOLE, 3);
            session.viewer.send(Message::Pause { lock_screen: false });
            let first_frame = session.viewer.message("the pause", |_, message| match message {
                Message::Paused { first_frame, locked: false, lock_failed: false, .. } => Some(*first_frame),
                _ => None,
            });
            let before = session.report(0);
            session.viewer.watch(A_WHILE);
            assert_eq!(session.report(0).encoded, before.encoded);
            assert!(session.viewer.shown(SOLE).iter().all(|frame| frame.number < first_frame), "{mode:?}");
            session.viewer.send(Message::Resume);
            session.viewer.message("the end of it", |_, message| {
                matches!(message, Message::Resumed { locked: false }).then_some(())
            });
            if mode != VideoMode::Stream {
                // Those that were given up are waited for by this viewer, which
                // does not know that it has to start over.
                break;
            }
            let next = session.viewer.frame(SOLE);
            assert!(next.keyframe && next.number >= first_frame);
        }
        session.end();
    }
}

#[test]
fn input_needs_no_focus_and_messages_about_views_do_nothing() {
    let mut session = begin(mac(), VideoMode::Stream);
    session.viewer.send(Message::FocusView(None));
    session.ask(desktop(1), Source::Desktop);
    session.viewer.send(Message::ListWindows { request: 1 });
    let key = InputEvent::Key { code: 3, down: true, flags: 0 };
    session.viewer.send(Message::Input(key));
    session.until("the key", |session| session.mac.did() == [Did::Desktop(key)]);
    session.viewer.watch(A_WHILE);
    let said = |message: &Message| matches!(message, Message::Windows { .. } | Message::ViewStopped { .. });
    assert!(!session.viewer.log.iter().any(|got| matches!(got, Got::Message(_, message) if said(message))));
    assert_eq!(session.mac.with(|world| world.lists), 0);
    session.viewer.frames(SOLE, 1);
    let mac = session.mac.clone();
    session.end();
    assert_eq!(mac.did(), [Did::Desktop(key), Did::DesktopLetGo]);
}

#[test]
fn another_display_and_a_smaller_maximum_are_followed() {
    let mut session = begin(mac(), VideoMode::Stream);
    session.viewer.frames(SOLE, 2);
    session.mac.with(|world| (world.display, world.display_id) = ((1600, 1000), 2));
    while session.viewer.frame(SOLE).size != (1600, 1000) {}
    session.viewer.send(Message::MaxResolution { cap: MaxRes::P720, view_width: 0, view_height: 0 });
    while session.viewer.frame(SOLE).size != (1152, 720) {}
    let hellos: Vec<_> = session
        .viewer
        .log
        .iter()
        .filter_map(|got| match got {
            Got::Message(None, Message::Hello { width, height, .. }) => Some((*width, *height)),
            _ => None,
        })
        .collect();
    assert_eq!(hellos, [SCREEN, (1600, 1000)]);
    session.end();
}

#[test]
fn a_display_that_cannot_be_captured_ends_the_session() {
    let mac = mac();
    mac.with(|world| world.source(DISPLAY).problem = Some(crate::stage::Problem::Failed("made up".into())));
    let (_viewer, host) = connect(Views::Off);
    let ended = run_on(Arc::new(mac), host, options(VideoMode::Stream), Arc::default());
    assert_eq!(ended, Err("made up".into()));
}
