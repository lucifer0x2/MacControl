//! What the controller does while a queue that built up empties again.

use super::*;

const NATIVE: (u32, u32) = (3024, 1964);
const CALM: Signals = Signals { delay_p50_ms: Some(5), backlog_ms: 0, used_bps: None };

fn late_by(ms: u32) -> Signals {
    Signals { delay_p50_ms: Some(ms), backlog_ms: 0, used_bps: None }
}

#[test]
fn a_queue_that_is_draining_is_not_cut_again() {
    let mut c = Controller::with_bitrate(NATIVE, 0, 40_000_000);
    // A collapse: the delay jumps and keeps growing for a second.
    assert_eq!(c.update(0, late_by(400)).bitrate_bps, 32_000_000);
    assert_eq!(c.update(250, late_by(900)).bitrate_bps, 32_000_000, "inside the hold period");
    assert_eq!(c.update(500, late_by(1_500)).bitrate_bps, 25_600_000, "still growing: cut again");
    // Then the queue empties over two seconds. The delay is far over the
    // limit all the while, and the bitrate stays where it is.
    let mut t = 750;
    for delay in [1_400, 1_200, 1_000, 800, 600, 400, 200, 90] {
        assert_eq!(c.update(t, late_by(delay)).bitrate_bps, 25_600_000, "delay {delay} ms");
        t += 250;
    }
    // It does not rise either until the path has been quiet for a while.
    assert_eq!(c.update(t, CALM).bitrate_bps, 25_600_000);
}

#[test]
fn a_delay_that_stops_falling_is_cut_again() {
    let mut c = Controller::with_bitrate(NATIVE, 0, 40_000_000);
    c.update(0, late_by(1_000));
    assert_eq!(c.update(500, late_by(700)).bitrate_bps, 32_000_000, "falling");
    assert_eq!(c.update(750, late_by(695)).bitrate_bps, 25_600_000, "5 ms in 250 ms is not falling");
    assert_eq!(c.update(1_250, late_by(700)).bitrate_bps, 20_480_000, "rising again");
}

#[test]
fn a_backlog_on_the_host_that_shrinks_counts_as_draining_too() {
    let mut c = Controller::with_bitrate(NATIVE, 0, 10_000_000);
    let backlog = |ms: u32| Signals { delay_p50_ms: None, backlog_ms: ms, used_bps: None };
    assert_eq!(c.update(0, backlog(600)).bitrate_bps, 8_000_000);
    assert_eq!(c.update(500, backlog(400)).bitrate_bps, 8_000_000);
    assert_eq!(c.update(1_000, backlog(400)).bitrate_bps, 6_400_000);
}
