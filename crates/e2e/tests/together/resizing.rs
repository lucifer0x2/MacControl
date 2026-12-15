//! A window that changes its size, because the viewer asks for it or because
//! its app or the user of that Mac does. That no picture is stretched, and each
//! has the size that was said of it, is checked for every one by `Rig::end`.

use crate::in_every_mode;
use crate::support::window::pointer;
use crate::support::{until, Rig, Setup, Window, LETTER};
use macremote_host::stage::Points;
use macremote_host::synthetic::Did;
use macremote_proto::{Size, WindowState};
use std::time::Duration;

fn start(setup: Setup) -> (Rig, Window) {
    let rig = Rig::connected(setup, false);
    let window = rig.open(LETTER);
    window.remote.set_focused(true);
    window.ready();
    (rig, window)
}

/// Sizes of other shapes, in points.
fn sizes(setup: Setup) -> [(u32, u32); 4] {
    match setup.hardware {
        true => [(640, 500), (900, 500), (333, 777), (800, 600)],
        false => [(130, 100), (180, 100), (66, 154), (160, 120)],
    }
}

fn takes_size(rig: &Rig, (width, height): (u32, u32)) {
    rig.machine.mac.with(|world| {
        world.windows.get_mut(&LETTER).unwrap().points = Points { width: width.into(), height: height.into() };
    });
}

fn points(state: WindowState) -> (u32, u32) {
    (state.points.width(), state.points.height())
}

/// The picture that the host has named is there, and shows the size it has said.
fn is_shown(window: &Window, state: WindowState) {
    until("a picture in the new size", || window.in_step() == Some(state.geometry));
    let latest = window.screen.latest().unwrap();
    let shape = |(width, height): (u32, u32)| f64::from(width) / f64::from(height);
    assert!((shape(latest.size) / shape(points(state)) - 1.0).abs() < 0.03, "{latest:?} is not {state:?}");
    let named = window
        .screen
        .pictures()
        .into_iter()
        .find(|picture| picture.key == latest.key && picture.number == state.first_frame);
    assert!(named.is_some_and(|picture| picture.keyframe), "{named:?} in a new size");
}

fn the_viewer_asks(setup: Setup) {
    let (rig, window) = start(setup);
    let first = window.key();
    for (request, size) in (1..).zip(sizes(setup)) {
        let geometry = window.state().unwrap().geometry;
        let state = window.resize(request, size);
        assert_eq!(points(state), size);
        assert_eq!(state.geometry, geometry + 1);
        is_shown(&window, state);
        assert!(rig.machine.mac.did().contains(&Did::Resize(LETTER, state.points)));
    }
    // The size it has already: an answer, and nothing else.
    let before = window.state().unwrap();
    let same = window.resize(9, points(before));
    assert_eq!(same, WindowState { resize: Some(9), ..before });
    assert_eq!(window.key(), first);
    rig.end();
}

in_every_mode!(
    the_viewer_asks,
    a_window_takes_the_size_the_viewer_asks_for,
    hw_a_window_takes_the_size_the_viewer_asks_for
);

fn the_app_has_its_own_mind(setup: Setup) {
    let (rig, window) = start(setup);
    let before = window.state().unwrap();

    // It stays as it is.
    rig.machine.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().rigid = true);
    let refused = window.resize(1, sizes(setup)[0]);
    assert_eq!(refused, WindowState { resize: Some(1), ..before }, "the answer says which size it has");
    rig.machine.mac.with(|world| world.windows.get_mut(&LETTER).unwrap().rigid = false);

    // It is never narrower than twice its height.
    *rig.machine.fits.lock().unwrap() = |asked| Size::new(asked.height() * 2, asked.height()).unwrap();
    for (request, size) in (2..).zip(sizes(setup)) {
        let state = window.resize(request, size);
        assert_eq!(points(state), (size.1 * 2, size.1), "{size:?} was asked for");
        is_shown(&window, state);
    }
    rig.end();
}

in_every_mode!(
    the_app_has_its_own_mind,
    a_window_that_makes_another_size_of_it_is_shown_in_that,
    hw_a_window_that_makes_another_size_of_it_is_shown_in_that
);

fn the_host_resizes(setup: Setup) {
    let (rig, window) = start(setup);
    for size in sizes(setup) {
        let before = window.news.len();
        takes_size(&rig, size);
        let state = window.hears("the new size", before, |news| match news {
            macremote_viewer::net::WindowNews::State(_, state) if points(*state) == size => Some(*state),
            _ => None,
        });
        assert_eq!(state.resize, None, "nobody asked for it");
        is_shown(&window, state);
    }
    // Somebody drags its corner for a while, and the user points at it meanwhile.
    let (width, height) = sizes(setup)[0];
    let before = window.state().unwrap().geometry;
    for step in 0..60 {
        takes_size(&rig, (width + step, height + step / 2));
        window.send(pointer(0.5, 0.5, 0));
        std::thread::sleep(Duration::from_millis(10));
    }
    until("the size it has in the end", || {
        window.state().is_some_and(|state| points(state) == (width + 59, height + 29))
    });
    let state = window.state().unwrap();
    is_shown(&window, state);
    assert!(state.geometry <= before + 3, "a drag is not a change with every step: {}", state.geometry - before);
    rig.end();
}

in_every_mode!(
    the_host_resizes,
    a_window_that_is_resized_on_the_host_is_shown_in_its_new_size,
    hw_a_window_that_is_resized_on_the_host_is_shown_in_its_new_size
);
