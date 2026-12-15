//! A window without the desktop: not a single picture of that is taken.

use super::viewer::Got;
use super::*;
use crate::stage::Points;
use macremote_proto::{Control, Name, Size, ViewOnly, WindowHandle};

fn no_desktop(session: &Session) {
    assert_eq!(session.monitor.view(0), None, "the desktop was never started");
    let (begun, pictures) = session.mac.with(|world| {
        let source = world.source(DISPLAY);
        (source.begun, source.pictures)
    });
    assert_eq!((begun, pictures), (0, 0), "nor captured");
}

#[test]
fn nothing_is_captured_until_the_viewer_asks_for_it() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    session.viewer.watch(A_WHILE);
    assert!(session.monitor.views().is_empty());
    assert_eq!(session.windows().len(), 2);
    let begun = session.mac.with(|world| [DISPLAY, LETTER, PAGE].map(|source| world.source(source).begun));
    assert_eq!(begun, [0; 3]);
    session.end();
}

#[test]
fn a_window_alone_never_touches_the_desktop() {
    for mode in MODES {
        let mac = mac();
        mac.with(|world| world.windows.get_mut(&LETTER).unwrap().icon = Some(small_png()));
        let mut session = Session::with_views(mac, mode);
        let key = session.start_window(LETTER, view(1, 1));
        let state = session.state(key);
        assert_eq!((state.geometry, state.first_frame, state.resize), (0, 0, None));
        assert_eq!(state.points, Size::new(160, 120).unwrap());
        assert_eq!(state.pixels, Size::new(320, 240).unwrap());
        session.viewer.message("the icon", |about, message| {
            (about == Some(key) && matches!(message, Message::AppIcon(_))).then_some(())
        });
        session.viewer.frames(key, 20);
        let place = |wanted: &dyn Fn(&Got) -> bool| session.viewer.log.iter().position(wanted).unwrap();
        let started = place(&|got| matches!(got, Got::Message(_, Message::ViewStarted { .. })));
        let state = place(&|got| matches!(got, Got::Message(_, Message::WindowState(_))));
        let frame = place(&|got| matches!(got, Got::Frame(_)));
        assert!(started < state && (mode != VideoMode::Stream || state < frame), "{started} {state} {frame}");
        let frames = session.viewer.shown(key);
        assert!(frames[0].keyframe && frames[0].number == 0, "{mode:?}");
        assert!(frames.windows(2).all(|pair| pair[0].number + 1 == pair[1].number), "{mode:?}");
        assert!(frames.iter().all(|frame| frame.mark.unwrap().source == LETTER as u16 && frame.size == (320, 240)));

        // Nor when the window is closed and another one opened.
        session.mac.with(|world| world.windows.remove(&LETTER));
        assert_eq!(session.stopped(key), StopReason::SourceClosed);
        let next = session.start_window(PAGE, view(2, 1));
        assert_eq!(session.viewer.frame(next).mark.unwrap().source, PAGE as u16);
        no_desktop(&session);
        session.end();
    }
}

#[test]
fn the_hands_say_whether_the_window_can_be_used() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    let first = session.state(key);
    if first.control != Control::Allowed {
        assert_eq!(first.control, Control::ViewOnly(ViewOnly::NotIdentified), "until it is known");
        assert_eq!(session.state(key).control, Control::Allowed);
    }
    session.end();
}

#[test]
fn what_cannot_be_shown_is_refused_with_the_reason() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let (letter, page) = (session.handle(LETTER), session.handle(PAGE));
    let mut refused = |key, source| {
        session.ask(key, source);
        session.stopped(key)
    };
    assert_eq!(refused(view(1, 1), Source::Window(WindowHandle(5))), StopReason::NotAvailable, "never offered");
    session.mac.with(|world| {
        world.windows.remove(&LETTER);
        world.windows.get_mut(&PAGE).unwrap().on_screen = false;
    });
    let mut refused = |key, source| {
        session.ask(key, source);
        session.stopped(key)
    };
    assert_eq!(refused(view(1, 3), Source::Window(letter)), StopReason::SourceClosed);
    assert_eq!(refused(view(1, 4), Source::Window(page)), StopReason::NotAvailable, "minimised");
    let begun = session.mac.with(|world| [DISPLAY, LETTER, PAGE].map(|source| world.source(source).begun));
    assert_eq!(begun, [0; 3]);
    session.end();
}

#[test]
fn a_minimised_window_keeps_its_view_and_is_not_captured_over_and_over() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 3);
    session.until("the hands", |session| session.mac.did().is_empty());
    session.mac.with(|world| {
        world.windows.get_mut(&LETTER).unwrap().on_screen = false;
        // As the system may do with a window it does not draw any more.
        world.end_captures(LETTER);
    });
    let hidden = Control::ViewOnly(ViewOnly::NotOnScreen);
    while session.state(key).control != hidden {}
    std::thread::sleep(Duration::from_millis(2_500));
    assert_eq!(session.mac.with(|world| world.source(LETTER).begun), 1);
    assert_eq!(session.report(1).state, ViewState::Running);

    session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().on_screen = true);
    while session.state(key).control != Control::Allowed {}
    let before = session.viewer.shown(key).len();
    let next = loop {
        let frame = session.viewer.frame(key);
        if frame.mark.unwrap().run == 2 {
            break frame;
        }
    };
    assert!(before > 0 && next.number > 0, "the same generation goes on");
    session.end();
}

#[test]
fn a_size_from_the_way_into_the_dock_is_none() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.frames(key, 3);
    let change = |session: &Session, animated: Option<Points>, on_screen| {
        session.mac.with(|world| {
            let window = world.windows.get_mut(&LETTER).unwrap();
            (window.animated, window.on_screen) = (animated, on_screen);
        })
    };
    let tile = Some(Points { width: 56.0, height: 48.0 });
    for animated in [Some(Points { width: 176.0, height: 121.0 }), tile] {
        change(&session, animated, true);
        session.viewer.watch(Duration::from_millis(500));
    }
    change(&session, None, false);
    let hidden = Control::ViewOnly(ViewOnly::NotOnScreen);
    while session.state(key).control != hidden {}
    // It stays there for a while, and comes out of it the same way.
    session.viewer.watch(Duration::from_millis(1_200));
    change(&session, tile, true);
    session.viewer.watch(Duration::from_millis(500));
    change(&session, None, true);
    session.viewer.watch(A_WHILE);
    let states = session.viewer.log.iter().filter_map(|got| match got {
        Got::Message(_, Message::WindowState(state)) => Some((state.geometry, state.points)),
        _ => None,
    });
    assert!(states.collect::<Vec<_>>().iter().all(|state| *state == (0, Size::new(160, 120).unwrap())));
    let frames = session.viewer.shown(key);
    assert!(frames.iter().all(|frame| frame.size == (320, 240)));
    assert_eq!((session.report(1).captures, session.report(1).state), (1, ViewState::Running));
    session.end();
}

#[test]
fn a_list_forgets_the_windows_that_are_gone_but_not_the_open_one() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let (letter, page) = (session.handle(LETTER), session.handle(PAGE));
    assert_eq!(session.handle(LETTER), letter, "a window keeps its handle");
    session.ask(view(1, 1), Source::Window(letter));
    session.started(view(1, 1));
    session.mac.with(|world| world.windows.values_mut().for_each(|window| window.on_screen = false));
    assert!(session.windows().is_empty());
    session.mac.with(|world| world.windows.values_mut().for_each(|window| window.on_screen = true));
    session.ask(view(2, 1), Source::Window(page));
    assert_eq!(session.stopped(view(2, 1)), StopReason::NotAvailable);
    assert_eq!(session.handle(LETTER), letter);
    assert_ne!(session.handle(PAGE), page);
    session.end();
}

/// Enough of a PNG for the checks on its way.
fn small_png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend([0, 0, 0, 16, 0, 0, 0, 16, 8, 6, 0, 0, 0, 1, 2, 3, 4]);
    png
}

#[test]
fn a_window_in_full_screen_is_not_opened_and_one_that_goes_there_stays_open() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let (letter, page) = (session.handle(LETTER), session.handle(PAGE));
    session.mac.with(|world| world.windows.get_mut(&PAGE).unwrap().full_screen = true);
    assert!(session.windows().iter().all(|info| info.handle != page), "not offered either");
    session.ask(view(2, 1), Source::Window(page));
    assert_eq!(session.stopped(view(2, 1)), StopReason::NotAvailable, "since it was listed");

    session.ask(view(1, 1), Source::Window(letter));
    session.started(view(1, 1));
    session.viewer.frames(view(1, 1), 2);
    // It is the same window in another size.
    session.mac.with(|world| {
        let window = world.windows.get_mut(&LETTER).unwrap();
        (window.full_screen, window.points) = (true, Points { width: 320.0, height: 200.0 });
    });
    session.viewer.message("the new size", |_, message| match message {
        Message::WindowState(state) if state.points.width() == 320 => Some(()),
        _ => None,
    });
    session.viewer.frames(view(1, 1), 2);
    session.end();
}

#[test]
fn the_title_of_an_open_window_follows_the_hosts_and_is_told_once() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    let told = |session: &mut Session, wanted: &str| {
        let wanted = Message::WindowTitle(Name::new(wanted));
        session.viewer.message("the title", |about, message| (about == Some(key) && *message == wanted).then_some(()))
    };
    // As it is now, which the list it was opened from may no longer say.
    told(&mut session, &format!("Window {LETTER}"));
    session.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().title = Some("Bản nháp — đã sửa".into()));
    told(&mut session, "Bản nháp — đã sửa");
    session.viewer.watch(Duration::from_millis(2500));
    let titles = |session: &Session| {
        let titles = session.viewer.log.iter().filter(|got| matches!(got, Got::Message(_, Message::WindowTitle(_))));
        titles.count()
    };
    assert_eq!(titles(&session), 2, "nothing more while it stays");
    session.end();
}
