use super::*;
use crate::synthetic::{SyntheticMac, Window, DISPLAY};
use crate::window::{Desktop as _, Identity, Mac};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

const CONFIG: CaptureConfig = CaptureConfig { width: 64, height: 64, fps: 60, bgra: false };
const SOON: Duration = Duration::from_secs(5);

fn mac() -> SyntheticMac {
    SyntheticMac::new((64, 64), "dev.macremote.test.unused")
}

/// Says something for every picture that comes through.
fn picture(mac: &SyntheticMac, subject: Subject) -> (Picture, Receiver<()>) {
    let (came, pictures) = mpsc::channel();
    let picture = Picture::new(Arc::new(mac.clone()), subject, move |_| _ = came.send(()), || (), Default::default());
    (picture, pictures)
}

/// Both steps at once.
fn capture(picture: &mut Picture, now_ms: u64) -> Step {
    picture.find(now_ms);
    match picture.wait() {
        Step::Found(_) => {
            picture.begin(CONFIG);
            picture.wait()
        }
        step => step,
    }
}

#[test]
fn it_is_back_after_a_stop_only_once_a_capture_runs() {
    let mac = mac();
    let (mut picture, _pictures) = picture(&mac, Subject::Display);
    assert_eq!(capture(&mut picture, 0), Step::Began);
    assert!(!picture.broken(0) && !picture.came_back(), "it was never away");

    picture.stop();
    mac.with(|world| world.display_awake = false);
    for now in [10, 10 + RETRY_MS] {
        assert!(picture.broken(now) && !picture.came_back());
        assert!(matches!(capture(&mut picture, now), Step::Failed(_)));
        assert!(!picture.came_back(), "the display still sleeps");
        assert!(!picture.broken(now + RETRY_MS - 1), "not tried all the time");
    }
    mac.with(|world| world.display_awake = true);
    assert_eq!(capture(&mut picture, 10 + 2 * RETRY_MS), Step::Began);
    assert!(picture.came_back());
    assert!(!picture.came_back(), "said once");
}

#[test]
fn one_that_the_system_stops_at_once_does_not_count() {
    let mac = mac();
    let (mut picture, _pictures) = picture(&mac, Subject::Display);
    capture(&mut picture, 0);
    picture.stop();
    assert_eq!(capture(&mut picture, 0), Step::Began);
    mac.with(|world| world.end_captures(DISPLAY));
    assert!(!picture.came_back());
    assert_eq!(capture(&mut picture, RETRY_MS), Step::Began);
    assert!(picture.came_back());
    // Lost without a pause: there is nobody to tell.
    mac.with(|world| world.end_captures(DISPLAY));
    assert!(picture.broken(2 * RETRY_MS));
    capture(&mut picture, 2 * RETRY_MS);
    assert!(!picture.came_back());
}

#[test]
fn the_first_capture_that_breaks_is_tried_again_at_once() {
    let mac = mac();
    let (mut picture, _pictures) = picture(&mac, Subject::Display);
    capture(&mut picture, 100);
    mac.with(|world| world.end_captures(DISPLAY));
    assert!(picture.broken(101));
}

#[test]
fn no_picture_comes_after_a_stop_however_late_the_capture_is() {
    let mac = mac();
    mac.with(|world| world.source(DISPLAY).late = 3);
    let (mut picture, pictures) = picture(&mac, Subject::Display);
    capture(&mut picture, 0);
    pictures.recv_timeout(SOON).unwrap();
    picture.stop();
    while pictures.try_recv().is_ok() {}
    let drawn = mac.with(|world| world.source(DISPLAY).pictures);
    while mac.with(|world| world.source(DISPLAY).pictures) < drawn + 3 {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(pictures.recv_timeout(Duration::from_millis(50)).is_err());
}

#[test]
fn a_capture_that_is_given_up_while_it_begins_ends_by_itself() {
    let mac = mac();
    let (mut picture, pictures) = picture(&mac, Subject::Display);
    picture.find(0);
    assert!(matches!(picture.wait(), Step::Found(_)));
    picture.begin(CONFIG);
    picture.stop();
    while mac.with(|world| (world.source(DISPLAY).begun, world.source(DISPLAY).running)) != (1, 0) {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(pictures.try_recv().is_err());
    assert_eq!(picture.poll(), Step::Nothing);
}

#[test]
fn another_main_display_breaks_the_desktops_capture_and_no_other() {
    let mac = mac();
    let window = Identity { window: 5, pid: 1, started: Mac::new().started(std::process::id() as i32).unwrap() };
    mac.with(|world| world.windows.insert(5, Window::new(32.0, 32.0)));
    let ((mut desktop, _desktops), (mut window, _windows)) =
        (picture(&mac, Subject::Display), picture(&mac, Subject::Window(window)));
    capture(&mut desktop, 0);
    capture(&mut window, 0);
    mac.with(|world| world.display_id = 2);
    assert!(desktop.broken(RETRY_MS) && !window.broken(RETRY_MS));
    mac.with(|world| world.windows.remove(&5));
    mac.with(|world| world.end_captures(5));
    assert!(window.broken(RETRY_MS));
    assert_eq!(capture(&mut window, RETRY_MS), Step::Failed(Problem::NoSource), "and never anything else instead");
}
