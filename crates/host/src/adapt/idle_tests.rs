//! What the controller does while the stream uses little of its target.

use super::*;

const NATIVE: (u32, u32) = (3024, 1964);

fn calm_using(bps: Option<u32>) -> Signals {
    Signals { delay_p50_ms: Some(5), backlog_ms: 0, used_bps: bps }
}

/// The bitrate after a calm minute, read every 250 ms.
fn after_a_calm_minute(start_bps: u32, used_bps: Option<u32>) -> u32 {
    let mut c = Controller::with_bitrate(NATIVE, 0, start_bps);
    (1..=240).map(|step| c.update(step * 250, calm_using(used_bps)).bitrate_bps).last().unwrap()
}

#[test]
fn a_still_screen_does_not_raise_a_high_target() {
    assert_eq!(after_a_calm_minute(20_000_000, Some(2_000_000)), 20_000_000);
}

#[test]
fn a_stream_that_uses_half_its_target_raises_it() {
    assert_eq!(after_a_calm_minute(20_000_000, Some(20_000_000)), MAX_BITRATE);
    // Use that stays at 12 Mbps proves targets up to twice that, not more.
    let reached = after_a_calm_minute(20_000_000, Some(12_000_000));
    assert!((24_000_000..26_000_000).contains(&reached), "{reached}");
}

#[test]
fn a_low_target_recovers_on_a_still_screen_up_to_the_start_bitrate() {
    // After trouble the picture is small; it must not stay small until
    // something moves.
    let reached = after_a_calm_minute(3_000_000, Some(100_000));
    assert!((START_BITRATE..START_BITRATE + START_BITRATE / 12).contains(&reached), "{reached}");
    let c = Controller::with_bitrate(NATIVE, 0, reached);
    assert_eq!((c.target().width, c.target().height), NATIVE, "enough for the full picture");
}

#[test]
fn without_a_measurement_the_target_rises_as_before() {
    assert_eq!(after_a_calm_minute(20_000_000, None), MAX_BITRATE);
}

#[test]
fn a_pause_is_no_proof_for_a_higher_bitrate() {
    let mut c = Controller::new((3024, 1964), 0);
    let before = c.target().bitrate_bps;
    for pause in 1..=5u64 {
        let resumed = pause * 600_000;
        c.resume(resumed);
        // What is used is not known at first, and then little.
        c.update(resumed + 250, Signals { used_bps: None, ..Signals::default() });
        for step in 4..40 {
            c.update(resumed + step * 250, Signals { used_bps: Some(500_000), ..Signals::default() });
        }
        assert_eq!(c.target().bitrate_bps, before);
    }
}
