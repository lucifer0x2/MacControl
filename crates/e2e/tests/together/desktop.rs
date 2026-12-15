//! Desktop, as it was before there were windows.

use crate::in_every_mode;
use crate::support::screen::Seen;
use crate::support::{until, Rig, Setup, LETTER};
use macremote_host::synthetic::{Did, DISPLAY};
use macremote_proto::buttons::LEFT;
use macremote_proto::InputEvent;
use macremote_viewer::net::{Desktop, Listing, NotOpened};

const KEY: InputEvent = InputEvent::Key { code: 0, down: true, flags: 0 };

fn events() -> Vec<InputEvent> {
    vec![
        InputEvent::Pointer { x: 0.25, y: 0.75, buttons: 0, clicks: 0 },
        InputEvent::Pointer { x: 0.25, y: 0.75, buttons: LEFT, clicks: 1 },
        InputEvent::Pointer { x: 0.5, y: 0.5, buttons: LEFT, clicks: 0 },
        InputEvent::Pointer { x: 0.5, y: 0.5, buttons: 0, clicks: 1 },
        InputEvent::Scroll { dx: 0.0, dy: -3.0, precise: true },
        KEY,
        InputEvent::Key { code: 0, down: false, flags: 0 },
    ]
}

/// What was done on the display so far, apart from letting go.
fn arrived(rig: &Rig) -> Vec<InputEvent> {
    let did = rig.machine.mac.did();
    did.iter().filter_map(|did| if let Did::Desktop(event) = did { Some(*event) } else { None }).collect()
}

fn shown_and_used(setup: Setup) {
    let rig = Rig::connected(setup, true);
    let pictures = rig.desktop.more(10);
    assert!(rig.is_fresh(&pictures[0]), "{:?}", pictures[0]);
    assert_eq!(rig.link.desktop(), Desktop::On);

    rig.link.desktop_input(KEY);
    rig.link.set_desktop_focused(true);
    events().into_iter().for_each(|event| rig.link.desktop_input(event));
    until("the input arrives", || arrived(&rig).len() == events().len());
    assert_eq!(arrived(&rig), events(), "and nothing from before Desktop had the focus");

    rig.link.set_desktop_focused(false);
    rig.link.desktop_input(KEY);
    rig.desktop.more(10);
    assert_eq!(arrived(&rig).len(), events().len(), "nothing without the focus");
    rig.end();
}

in_every_mode!(shown_and_used, the_desktop_is_shown_and_takes_input, hw_the_desktop_is_shown_and_takes_input);

fn shown_behind_a_lock(setup: Setup) {
    let rig = Rig::new(setup);
    rig.machine.mac.with(|world| world.locked = true);
    rig.connect();
    let first = rig.desktop.more(5)[0];
    assert!(rig.link.locked());
    rig.link.set_desktop_focused(true);
    events().into_iter().for_each(|event| rig.link.desktop_input(event));
    until("the password can be typed", || arrived(&rig) == events());
    rig.link.list_windows();
    until("an answer", || rig.link.window_list().listing == Listing::Locked);
    assert_eq!(rig.machine.mac.with(|world| world.lists), 0, "nobody looks at what is behind the lock");

    for locked in [false, true, false] {
        rig.lock(locked);
        let more = rig.desktop.more(5);
        assert!(more.iter().all(|picture| picture.key == first.key), "Desktop goes on as it was");
    }
    assert_eq!(rig.machine.mac.with(|world| world.source(DISPLAY).begun), 1);
    rig.lock(true);
    let handle = macremote_proto::WindowHandle(1);
    assert_eq!(rig.try_open(1, handle).err(), Some(NotOpened::Locked));
    rig.end();
}

in_every_mode!(
    shown_behind_a_lock,
    a_locked_mac_is_shown_and_can_be_unlocked,
    hw_a_locked_mac_is_shown_and_can_be_unlocked
);

/// A monitor is plugged in there, or the virtual display of a Mac that slept
/// gives way to the real one.
fn another_display(setup: Setup) {
    let rig = Rig::connected(setup, true);
    let window = rig.open(LETTER);
    let key = window.ready();
    let first = rig.desktop.more(3)[0];
    let display = if setup.hardware { (1280, 960) } else { (480, 360) };
    rig.machine.mac.with(|world| (world.display, world.display_id) = (display, world.display_id + 1));
    let picture = rig.desktop.seen.wait("a picture of the other display", |seen| {
        seen.iter().find_map(|seen| match seen {
            Seen::Picture(picture) if picture.mark.run > first.mark.run => Some(*picture),
            _ => None,
        })
    });
    assert!(picture.keyframe && picture.size.0 * 3 == picture.size.1 * 4, "{picture:?}");
    assert_eq!(picture.key, first.key, "that is the host's own business");
    window.screen.more(5);
    assert_eq!((window.key(), rig.host().view(1).captures), (key, 1), "and nothing to the window");
    rig.end();
}

in_every_mode!(
    another_display,
    desktop_changes_over_to_another_display_and_a_window_does_not_notice,
    hw_desktop_changes_over_to_another_display_and_a_window_does_not_notice
);
