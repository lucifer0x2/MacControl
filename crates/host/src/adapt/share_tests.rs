//! How several views share the one bitrate, and that one of them is not held
//! back by what another does.

use super::*;

const DESKTOP: u16 = 0;
const WINDOW: u16 = 1;
const SECOND: u16 = 2;
const SCREEN: (u32, u32) = (3024, 1964);
const PAGE: (u32, u32) = (1600, 1200);
const CALM: Signals = Signals { delay_p50_ms: Some(5), backlog_ms: 0, used_bps: None };
const LATE: Signals = Signals { delay_p50_ms: Some(200), backlog_ms: 0, used_bps: None };

/// Desktop and a window at 10 Mbps, the window with the focus.
fn two() -> Budget {
    let mut budget = Budget::starting_at(0, 10_000_000);
    budget.add(0, DESKTOP, SCREEN);
    budget.add(0, WINDOW, PAGE);
    budget.focus(0, Some(WINDOW));
    budget
}

fn bitrates(budget: &Budget) -> Vec<u32> {
    [DESKTOP, WINDOW, SECOND].iter().filter_map(|view| budget.target(*view)).map(|target| target.bitrate_bps).collect()
}

#[test]
fn the_focused_view_gets_most_and_one_alone_gets_it_all() {
    let mut budget = Budget::starting_at(0, 10_000_000);
    assert_eq!(budget.target(DESKTOP), None, "nothing runs yet");
    budget.add(0, DESKTOP, SCREEN);
    assert_eq!(bitrates(&budget), [10_000_000], "without the focus too");
    budget.add(0, WINDOW, PAGE);
    assert_eq!(bitrates(&budget), [5_000_000, 5_000_000], "nobody has the focus");
    budget.focus(0, Some(WINDOW));
    assert_eq!(bitrates(&budget), [3_000_000, 7_000_000]);
    budget.focus(0, Some(DESKTOP));
    assert_eq!(bitrates(&budget), [7_000_000, 3_000_000]);
    budget.add(0, SECOND, PAGE);
    assert_eq!(bitrates(&budget), [7_000_000, 1_500_000, 1_500_000]);
    budget.remove(0, DESKTOP);
    assert_eq!(bitrates(&budget), [5_000_000, 5_000_000], "the one with the focus is gone");
    budget.remove(0, WINDOW);
    assert_eq!(bitrates(&budget), [10_000_000]);
    budget.remove(0, WINDOW);
    assert_eq!(bitrates(&budget), [10_000_000], "removed twice");
}

#[test]
fn a_view_in_the_back_keeps_a_minimum_and_never_takes_more_than_half() {
    let mut budget = two();
    for step in 0..120 {
        budget.update(step * 250, LATE);
    }
    assert_eq!(budget.bitrate_bps(), MIN_BITRATE);
    assert_eq!(bitrates(&budget), [300_000, 700_000]);
    budget.add(0, SECOND, PAGE);
    assert_eq!(bitrates(&budget), [250_000, 500_000, 250_000]);
    for view in 3..10 {
        budget.add(0, view, PAGE);
    }
    assert_eq!(budget.target(WINDOW).unwrap().bitrate_bps, 500_000);
    let all: u32 = (0..10).map(|view| budget.target(view).unwrap().bitrate_bps).sum();
    assert!(all.abs_diff(MIN_BITRATE) <= 10, "{all}");
}

#[test]
fn a_new_share_changes_the_size_only_once_it_lasts_and_then_in_one_step() {
    let mut budget = Budget::starting_at(0, 14_000_000);
    budget.add(0, DESKTOP, SCREEN);
    assert_eq!(budget.target(DESKTOP).unwrap().height, 1964);
    budget.add(100, WINDOW, PAGE);
    budget.focus(100, Some(WINDOW));
    let desktop = |budget: &Budget| budget.target(DESKTOP).map(|t| (t.bitrate_bps, t.height, t.fps)).unwrap();
    assert_eq!(desktop(&budget), (4_200_000, 1964, 60), "the bitrate at once");
    budget.update(850, CALM);
    assert_eq!(desktop(&budget), (4_200_000, 1964, 60));

    // There and back again within a second: no new size, and the wait starts over.
    budget.focus(900, Some(DESKTOP));
    budget.focus(1_000, Some(WINDOW));
    budget.update(1_850, CALM);
    assert_eq!(desktop(&budget).1, 1964);
    budget.update(2_000, CALM);
    assert_eq!(desktop(&budget), (4_200_000, 1080, 30), "past 1440p and 1080p60");
    // Up again the same way, not after the five seconds of a path that recovers.
    budget.remove(2_010, WINDOW);
    budget.update(2_900, CALM);
    assert_eq!(desktop(&budget), (14_000_000, 1080, 30));
    budget.update(3_010, CALM);
    assert_eq!(desktop(&budget).1, 1964);
}

#[test]
fn a_view_that_starts_has_the_size_for_its_share_from_the_first_picture() {
    let mut budget = Budget::starting_at(0, 10_000_000);
    budget.add(0, WINDOW, PAGE);
    budget.focus(0, Some(WINDOW));
    budget.add(5_000, DESKTOP, SCREEN);
    let target = budget.target(DESKTOP).unwrap();
    assert_eq!((target.bitrate_bps, target.height, target.fps), (3_000_000, 1080, 30));
    budget.set_ceiling(DESKTOP, MaxRes::P720, 0);
    assert_eq!(budget.target(DESKTOP).unwrap().height, 720);
    assert_eq!(budget.target(WINDOW).unwrap().height, 1200, "each view has a maximum of its own");
}

#[test]
fn a_fixed_bitrate_is_shared_out_all_the_same() {
    let mut budget = Budget::new(0, Some(10_000_000));
    budget.add(0, DESKTOP, SCREEN);
    budget.add(0, WINDOW, PAGE);
    budget.focus(0, Some(WINDOW));
    for step in 0..100 {
        budget.update(step * 250, LATE);
    }
    assert_eq!(bitrates(&budget), [3_000_000, 7_000_000]);
    assert_eq!(budget.target(DESKTOP).unwrap().height, 1080, "with the size for its share");
    budget.remove(30_000, WINDOW);
    assert_eq!(bitrates(&budget), [10_000_000]);
}

#[test]
fn what_is_proven_is_what_all_views_used_together() {
    let budget = two();
    assert_eq!(budget.proof(&[(DESKTOP, Some(3_000_000)), (WINDOW, Some(20_000))]), Some(3_020_000));
    // One that has just started has no figure yet, and adds nothing.
    assert_eq!(budget.proof(&[(DESKTOP, None), (WINDOW, Some(7_000_000))]), Some(7_000_000));
    assert_eq!(budget.proof(&[(DESKTOP, None), (WINDOW, None)]), Some(0));
    assert_eq!(budget.proof(&[(DESKTOP, None)]), None, "alone it counts as it always has");
}

#[test]
fn the_worst_view_slows_all_of_them_down() {
    let mut budget = two();
    budget.update(1_000, LATE);
    assert_eq!(bitrates(&budget), [2_400_000, 5_600_000]);
}

#[test]
fn a_session_without_a_view_learns_nothing_about_the_path() {
    let mut budget = Budget::starting_at(0, 10_000_000);
    for step in 0..400 {
        budget.update(step * 250, CALM);
    }
    budget.add(100_000, WINDOW, PAGE);
    assert_eq!(bitrates(&budget), [10_000_000]);
    budget.update(102_000, CALM);
    assert_eq!(bitrates(&budget), [10_000_000], "quiet for three seconds first");
    budget.update(103_000, CALM);
    assert_eq!(bitrates(&budget), [10_800_000]);
}

/// Runs two minutes in which each view uses this much of its share, and returns
/// the highest rate and the most that was really used at once.
fn two_minutes(budget: &mut Budget, uses: &[(u16, f64)]) -> (u32, u32) {
    let (mut most, mut most_used) = (0, 0);
    for step in 1..480 {
        let used: Vec<(u16, Option<u32>)> = uses
            .iter()
            .map(|(view, part)| (*view, budget.target(*view).map(|t| (f64::from(t.bitrate_bps) * part) as u32)))
            .collect();
        most_used = most_used.max(used.iter().filter_map(|(_, used)| *used).sum());
        budget.update(step * 250, Signals { used_bps: budget.proof(&used), ..CALM });
        most = most.max(budget.bitrate_bps());
    }
    (most, most_used)
}

#[test]
fn the_rate_stays_within_twice_of_what_was_really_used() {
    // Without proof it goes a step beyond where it starts, and no further.
    let unproven = START_BITRATE + START_BITRATE / 12;
    for uses in [[(DESKTOP, 1.0), (WINDOW, 0.0)], [(DESKTOP, 0.0), (WINDOW, 1.0)], [(DESKTOP, 0.9), (WINDOW, 0.2)]] {
        let mut budget = two();
        let (most, used) = two_minutes(&mut budget, &uses);
        let allowed = unproven.max((f64::from(used) * 2.0 * 1.08) as u32);
        assert!(most <= allowed, "{uses:?}: {most} with {used} used");
    }
    let (most, _) = two_minutes(&mut two(), &[(DESKTOP, 0.0), (WINDOW, 1.0)]);
    assert_eq!(most, MAX_BITRATE, "the focused view proves the path by itself");
}

#[test]
fn without_a_focus_the_last_shares_stay() {
    let mut budget = two();
    budget.focus(1_000, None);
    assert_eq!(bitrates(&budget), [3_000_000, 7_000_000]);
    budget.focus(2_000, Some(DESKTOP));
    assert_eq!(bitrates(&budget), [7_000_000, 3_000_000]);
    budget.focus(2_000, None);
    budget.remove(3_000, DESKTOP);
    budget.add(3_000, SECOND, PAGE);
    assert_eq!(bitrates(&budget), [5_000_000, 5_000_000], "the one that had it is gone");
}

#[test]
fn views_that_come_and_go_quickly_prove_nothing() {
    let mut budget = Budget::starting_at(0, 20_000_000);
    for step in 0..240 {
        // Never long enough for a figure.
        budget.add(step * 500, WINDOW, PAGE);
        budget.update(step * 500 + 250, Signals { used_bps: budget.proof(&[(WINDOW, None)]), ..CALM });
        budget.remove(step * 500 + 400, WINDOW);
    }
    assert_eq!(budget.bitrate_bps(), 20_000_000);
}
