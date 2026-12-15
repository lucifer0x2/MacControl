//! Desktop switched off and on beside a window that is being used.

use crate::in_every_mode;
use crate::support::screen::Picture;
use crate::support::typist::{arrived, held, Held, Stop, Typist};
use crate::support::window::key;
use crate::support::{until, Rig, Setup, Told, Window, LETTER};
use macremote_host::session::ViewState;
use macremote_host::synthetic::pictures::Mark;
use macremote_host::synthetic::DISPLAY;
use macremote_proto::buttons::LEFT;
use macremote_proto::{InputEvent, StopReason, ViewKey};
use macremote_viewer::net::Desktop;
use std::time::{Duration, Instant};

const TOGGLES: usize = 10;

/// A window that is used, and Desktop off.
fn start(setup: Setup) -> (Rig, Window) {
    let rig = Rig::connected(setup, false);
    // Captures still draw a few pictures after they were given up.
    rig.machine.mac.with(|world| world.source(DISPLAY).late = 5);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    (rig, window)
}

/// Waits until the window has been sent so many frames more, and checks that
/// nothing about Desktop has changed meanwhile.
fn desktop_stands_still(rig: &Rig, frames: u64) {
    let host = rig.host();
    let (stopped, before) = (host.view(0), host.view(1));
    assert_eq!(stopped.state, ViewState::Stopped(StopReason::Asked));
    until("the window goes on", || host.view(1).frames >= before.frames + frames);
    assert_eq!(host.view(0), stopped, "captures, pictures, frames and bytes of Desktop after it was stopped");
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).running), 0);
}

/// On a Mac that has too much to do a picture may come this late (see
/// `Timing::behind_ms`). Then the viewer has the host skip ahead, and the frames
/// that go missing are the next ones. That is no restart.
fn was_behind(rig: &Rig, shown: &[Picture], gap: usize) -> bool {
    const LATE: Duration = Duration::from_millis(200);
    let (before, after) = (shown[gap], shown[gap + 1]);
    let late = |mark: Mark, at: Instant| {
        rig.machine.drawn(mark).is_some_and(|drawn| at.saturating_duration_since(drawn.at) >= LATE)
    };
    let missing = Mark { count: before.mark.count + 1, ..before.mark };
    let mut lately = shown[..=gap].iter().rev().take_while(|picture| after.at - picture.at < Duration::from_secs(2));
    late(missing, after.at) || lately.any(|picture| late(picture.mark, picture.at))
}

/// One stream from the first picture to the last, over one connection.
fn window_never_noticed(rig: &Rig, window: &Window) {
    let pictures = window.screen.pictures();
    let first = pictures[0];
    assert!(pictures.iter().all(|picture| picture.key == first.key && picture.mark.run == 1), "one generation");
    assert!(rig.is_fresh(&first), "{first:?}");
    let follows = |index: &usize| pictures[*index].number + 1 == pictures[*index + 1].number;
    let gaps: Vec<usize> = (0..pictures.len() - 1).filter(|index| !follows(index)).collect();
    for gap in &gaps {
        let around = &pictures[*gap..=gap + 1];
        assert!(was_behind(rig, &pictures, *gap), "frames of the window are missing: {around:?}");
    }
    if !gaps.is_empty() {
        println!("{:?}: skipped ahead {} times, as the picture was behind", rig.setup.mode, gaps.len());
    }
    assert_eq!((rig.route.dialled.len(), rig.route.hosts.len()), (1, 1), "one connection");
    let connections = rig.told.with(|told| told.iter().filter(|told| matches!(told, Told::Connected(_))).count());
    assert_eq!(connections, 1);
}

fn toggled_while_typing(setup: Setup) {
    let (rig, window) = start(setup);
    let stop = Stop::default();
    let sent = std::thread::scope(|scope| {
        let _stop = stop.at_last();
        let typist = Typist::start(scope, &window, &stop);
        let mut before: Option<ViewKey> = None;
        for _ in 0..TOGGLES {
            rig.link.set_desktop(true);
            let first = rig.desktop.first_after(before);
            assert!(rig.is_fresh(&first), "a fresh picture: {first:?}");
            rig.desktop.more(3);
            rig.desktop_off();
            until("the picture is gone", || rig.desktop.is_clear());
            desktop_stands_still(&rig, 5);
            assert_eq!(held(&rig.machine.mac.did()).desktop, Held::default().desktop);
            before = first.key;
        }
        stop.set();
        typist.sent()
    });
    let input = || arrived(&rig.machine.mac.did(), LETTER);
    until("the last input arrives", || input().len() >= sent.len());
    assert_eq!(input(), sent, "all of it, in order");
    assert!(sent.len() > 100, "the window was used: {} events", sent.len());
    assert_eq!(held(&rig.machine.mac.did()), Held::default(), "nothing is stuck");
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).begun), TOGGLES as u32);
    window_never_noticed(&rig, &window);
    rig.end();
}

in_every_mode!(
    toggled_while_typing,
    ten_toggles_of_desktop_do_not_disturb_a_window_in_use,
    hw_ten_toggles_of_desktop_do_not_disturb_a_window_in_use
);

fn toggled_with_keys_down(setup: Setup) {
    let (rig, window) = start(setup);
    for round in 0..TOGGLES as u16 {
        // A key that is down in the window when the user goes over to Desktop,
        window.send(key(50, true)).unwrap();
        rig.desktop_on();
        rig.link.set_desktop_focused(true);
        // and a key and a button that are down there when it is switched off.
        let down = [
            InputEvent::Key { code: round, down: true, flags: 0 },
            InputEvent::Pointer { x: 0.5, y: 0.5, buttons: LEFT, clicks: 1 },
        ];
        until("Desktop takes input", || {
            rig.link.desktop_input(down[0]);
            rig.link.desktop_input(down[1]);
            let held = held(&rig.machine.mac.did());
            held.desktop.1 == LEFT && held.window == Held::default().window
        });
        rig.desktop_off();
        assert_eq!(held(&rig.machine.mac.did()), Held::default(), "let go by the time Desktop has stopped");
        for event in down {
            rig.link.desktop_input(event);
        }
        rig.link.set_desktop_focused(false);
        desktop_stands_still(&rig, 3);
        assert_eq!(held(&rig.machine.mac.did()), Held::default(), "and nothing late is done");

        let before = arrived(&rig.machine.mac.did(), LETTER).len();
        until("the window takes input again", || {
            window.send(key(51, true));
            window.send(key(51, false));
            arrived(&rig.machine.mac.did(), LETTER).len() >= before + 2
        });
    }
    window.remote.set_focused(false);
    until("nothing is down", || held(&rig.machine.mac.did()) == Held::default());
    window_never_noticed(&rig, &window);
    rig.end();
}

in_every_mode!(
    toggled_with_keys_down,
    what_is_held_on_the_desktop_is_let_go_when_it_is_switched_off,
    hw_what_is_held_on_the_desktop_is_let_go_when_it_is_switched_off
);

fn toggled_as_fast_as_possible(setup: Setup) {
    let (rig, window) = start(setup);
    let stop = Stop::default();
    let sent = std::thread::scope(|scope| {
        let _stop = stop.at_last();
        let typist = Typist::start(scope, &window, &stop);
        // The link numbers the starts of all views, and the window's was the first.
        let (mut generation, mut on) = (window.key().generation, false);
        for last in [true, false, true, false] {
            for wanted in [!last, last].repeat(25) {
                generation += u32::from(wanted && !on);
                on = wanted;
                rig.link.set_desktop(wanted);
            }
            let newest = ViewKey { view: 0, generation };
            if last {
                rig.desktop.first_after(Some(ViewKey { generation: generation - 1, ..newest }));
                let pictures = rig.desktop.more(3);
                assert!(pictures.iter().all(|picture| picture.key == Some(newest)), "{newest}: {pictures:?}");
                // A picture can be faster than the word that the view has begun.
                until("Desktop is on", || rig.link.desktop() == Desktop::On);
                assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).running), 1);
            } else {
                until("the last one has stopped", || {
                    let report = rig.host().view(0);
                    (report.generation, report.state) == (generation, ViewState::Stopped(StopReason::Asked))
                });
                until("the picture is gone", || rig.desktop.is_clear());
                rig.desktop_stopped();
                assert_eq!(rig.link.desktop(), Desktop::Off);
                desktop_stands_still(&rig, 5);
            }
        }
        stop.set();
        typist.sent()
    });
    until("the last input arrives", || arrived(&rig.machine.mac.did(), LETTER).len() >= sent.len());
    assert_eq!(arrived(&rig.machine.mac.did(), LETTER), sent);
    window_never_noticed(&rig, &window);
    rig.end();
}

in_every_mode!(
    toggled_as_fast_as_possible,
    after_rapid_toggles_desktop_is_as_it_was_asked_for_last,
    hw_after_rapid_toggles_desktop_is_as_it_was_asked_for_last
);
