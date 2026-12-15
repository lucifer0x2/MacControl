use super::*;

const ROOM: Extent = (1500.0, 900.0);

const VIEW: ViewKey = ViewKey { view: 1, generation: 1 };
const NEXT_VIEW: ViewKey = ViewKey { view: 1, generation: 2 };

fn size(width: u32, height: u32) -> Size {
    Size::new(width, height).unwrap()
}

/// A window of 800 × 600 points, taken on as it is.
fn open() -> Fit {
    let mut fit = Fit::default();
    fit.settled((960.0, 640.0));
    assert_eq!(fit.told(VIEW, size(800, 600), None, ROOM), Some((800.0, 600.0)));
    fit.settled((800.0, 600.0));
    fit
}

#[test]
fn a_size_from_the_host_is_taken_on_and_not_sent_back() {
    let mut fit = open();
    assert_eq!(fit.resized((800.0, 600.0), true, ROOM), Outcome::Nothing, "macOS reports our own change");
    assert_eq!(fit.resized((800.5, 599.5), true, ROOM), Outcome::Nothing, "rounded");
    assert_eq!(fit.told(VIEW, size(800, 600), None, ROOM), None, "something else in the state has changed");
    assert_eq!(fit.told(VIEW, size(700, 500), None, ROOM), Some((700.0, 500.0)));
}

#[test]
fn the_user_resizes_and_the_host_agrees() {
    let mut fit = open();
    fit.hold();
    assert_eq!(fit.resized((1000.0, 700.0), true, ROOM), Outcome::Ask(1, size(1000, 700)));
    assert_eq!(fit.told(VIEW, size(1000, 700), Some(1), ROOM), None);
    assert_eq!(fit.resized((1000.0, 700.0), true, ROOM), Outcome::Nothing, "asked once");
}

#[test]
fn the_size_the_host_could_do_instead_is_taken_on() {
    let mut fit = open();
    assert_eq!(fit.resized((300.0, 200.0), true, ROOM), Outcome::Ask(1, size(300, 200)));
    assert_eq!(fit.told(VIEW, size(480, 360), Some(1), ROOM), Some((480.0, 360.0)));
    fit.settled((480.0, 360.0));
    assert_eq!(fit.resized((480.0, 360.0), true, ROOM), Outcome::Nothing);
}

#[test]
fn a_window_that_cannot_grow_there_keeps_its_size_here() {
    let mut fit = open();
    assert_eq!(fit.resized((1000.0, 700.0), true, ROOM), Outcome::Ask(1, size(1000, 700)));
    assert_eq!(fit.told(VIEW, size(800, 600), Some(1), ROOM), None, "refused: the picture is fitted in");
    // Zoomed to fill this screen, larger than the other one.
    assert_eq!(fit.resized((1500.0, 900.0), true, ROOM), Outcome::Ask(2, size(1500, 900)));
    assert_eq!(fit.told(VIEW, size(1440, 850), Some(2), ROOM), None, "as much as there is room for");
    assert_eq!(fit.resized((1500.0, 900.0), true, ROOM), Outcome::Nothing, "and nothing asked again");
    // What the window does by itself there is followed here.
    assert_eq!(fit.told(VIEW, size(700, 500), None, ROOM), Some((700.0, 500.0)));
}

#[test]
fn until_the_answer_comes_the_window_keeps_the_size_the_user_gave_it() {
    let mut fit = open();
    assert_eq!(fit.resized((1000.0, 700.0), true, ROOM), Outcome::Ask(1, size(1000, 700)));
    assert_eq!(fit.told(VIEW, size(900, 650), None, ROOM), None, "on its way to the size asked for");
    assert_eq!(fit.resized((1100.0, 750.0), true, ROOM), Outcome::Ask(2, size(1100, 750)));
    assert_eq!(fit.told(VIEW, size(1000, 700), Some(1), ROOM), None, "the answer to the last but one");
    assert_eq!(fit.told(VIEW, size(1100, 750), Some(2), ROOM), None);
}

#[test]
fn the_host_does_not_pull_a_window_out_of_the_users_hand() {
    let mut fit = open();
    fit.hold();
    assert_eq!(fit.told(VIEW, size(700, 500), None, ROOM), None);
    assert_eq!(fit.resized((800.0, 600.0), true, ROOM), Outcome::TakeOn((700.0, 500.0)), "let go where it was");
    fit.settled((700.0, 500.0));
    fit.hold();
    assert_eq!(fit.told(VIEW, size(600, 400), None, ROOM), None);
    assert_eq!(fit.resized((650.0, 450.0), true, ROOM), Outcome::Ask(1, size(650, 450)), "the user's counts");
}

#[test]
fn a_window_too_large_for_this_screen_is_shown_smaller_in_its_own_shape() {
    let mut fit = Fit::default();
    assert_eq!(fit.told(VIEW, size(3000, 1200), None, ROOM), Some((1500.0, 600.0)));
    fit.settled((1500.0, 600.0));
    // What is half as large here stays so there.
    assert_eq!(fit.resized((1200.0, 500.0), true, ROOM), Outcome::Ask(1, size(2400, 1000)));
    assert_eq!(fit.told(VIEW, size(2400, 1000), Some(1), ROOM), None);
    assert_eq!(fit.told(VIEW, size(1000, 800), None, ROOM), Some((1000.0, 800.0)), "now it fits as it is");
}

#[test]
fn a_window_that_cannot_be_resized_there_is_only_scaled_here() {
    let mut fit = open();
    assert_eq!(fit.resized((400.0, 300.0), false, ROOM), Outcome::Nothing);
    assert_eq!(fit.told(VIEW, size(800, 600), None, ROOM), None, "and stays so");
}

#[test]
fn a_view_that_starts_anew_answers_no_old_request() {
    let mut fit = open();
    assert_eq!(fit.resized((1000.0, 700.0), true, ROOM), Outcome::Ask(1, size(1000, 700)));
    assert_eq!(fit.told(NEXT_VIEW, size(800, 600), None, ROOM), Some((800.0, 600.0)));
    fit.settled((800.0, 600.0));
    assert_eq!(fit.told(NEXT_VIEW, size(700, 500), None, ROOM), Some((700.0, 500.0)));
    fit.settled((700.0, 500.0));
    assert_eq!(fit.resized((710.0, 510.0), true, ROOM), Outcome::Ask(2, size(710, 510)), "numbers go on");
}

#[test]
fn a_window_too_small_for_a_title_bar_gets_a_larger_one() {
    let mut fit = open();
    assert_eq!(fit.told(VIEW, size(2, 37), None, ROOM), Some(SMALLEST));
    fit.settled(SMALLEST);
    assert_eq!(fit.resized(SMALLEST, true, ROOM), Outcome::Nothing);
}

#[test]
fn a_side_the_user_leaves_alone_stays_as_it_is_there() {
    // Too narrow for this Mac's title bar, so it is wider here than there.
    let mut fit = open();
    assert_eq!(fit.told(VIEW, size(100, 500), None, ROOM), Some((160.0, 500.0)));
    fit.settled((160.0, 500.0));
    assert_eq!(fit.resized((160.0, 600.0), true, ROOM), Outcome::Ask(1, size(100, 600)));
    assert_eq!(fit.told(VIEW, size(100, 600), Some(1), ROOM), None);
    assert_eq!(fit.resized((200.0, 600.0), true, ROOM), Outcome::Ask(2, size(200, 600)));
    // Shown smaller than it is, where a point here is more than one there.
    let mut fit = open();
    assert_eq!(fit.told(VIEW, size(3001, 1501), None, ROOM), Some((1500.0, 750.0)));
    fit.settled((1500.0, 750.0));
    let Outcome::Ask(1, wanted) = fit.resized((1500.0, 600.0), true, ROOM) else { panic!("it is asked for") };
    assert_eq!(wanted.width(), 3001);
}

#[test]
fn a_side_that_was_asked_for_and_not_answered_yet_is_not_taken_back() {
    let mut fit = open();
    assert_eq!(fit.resized((1000.0, 600.0), true, ROOM), Outcome::Ask(1, size(1000, 600)));
    assert_eq!(fit.resized((1000.0, 700.0), true, ROOM), Outcome::Ask(2, size(1000, 700)));
}

#[test]
fn before_the_host_has_said_a_size_there_is_nothing_to_ask() {
    let mut fit = Fit::default();
    assert_eq!(fit.resized((500.0, 500.0), true, ROOM), Outcome::Nothing);
}

#[test]
fn a_window_grows_from_its_top_left_corner_and_stays_on_screen() {
    let screen = ((0.0, 50.0), (1500.0, 900.0));
    assert_eq!(placed((100.0, 800.0), (400.0, 300.0), screen), (100.0, 500.0));
    assert_eq!(placed((1300.0, 800.0), (400.0, 300.0), screen), (1100.0, 500.0), "moved in from the right");
    assert_eq!(placed((100.0, 200.0), (400.0, 300.0), screen), (100.0, 50.0), "moved up from below");
    assert_eq!(placed((-50.0, 990.0), (400.0, 300.0), screen), (0.0, 650.0), "down from above");
}
