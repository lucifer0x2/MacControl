use super::*;

const NATIVE: (u32, u32) = (3024, 1964);
const CALM: Signals = Signals { delay_p50_ms: Some(5), backlog_ms: 0, used_bps: None };
const LATE: Signals = Signals { delay_p50_ms: Some(200), backlog_ms: 0, used_bps: None };

/// A controller at 10 Mbps, which is the 1440p rung.
fn start() -> Controller {
    Controller::with_bitrate(NATIVE, 0, 10_000_000)
}

/// Feeds the same signals every 250 ms from `from` up to and including `to`.
fn run(c: &mut Controller, from: u64, to: u64, signals: Signals) -> Target {
    let mut t = from;
    let mut last = c.target();
    while t <= to {
        last = c.update(t, signals);
        t += 250;
    }
    last
}

#[test]
fn sizes_keep_aspect_ratio_and_even_dimensions() {
    assert_eq!(scaled_size(NATIVE, None), (3024, 1964));
    assert_eq!(scaled_size(NATIVE, Some(1440)), (2218, 1440));
    assert_eq!(scaled_size(NATIVE, Some(1080)), (1664, 1080));
    assert_eq!(scaled_size(NATIVE, Some(720)), (1110, 720));
    // Never larger than the display, and odd sizes become even.
    assert_eq!(scaled_size((1920, 1080), Some(1440)), (1920, 1080));
    assert_eq!(scaled_size((1920, 1080), Some(1080)), (1920, 1080));
    assert_eq!(scaled_size((1365, 767), None), (1366, 768));
}

#[test]
fn starts_at_the_rung_the_start_bitrate_reaches() {
    assert_eq!(start().target(), Target { bitrate_bps: 10_000_000, width: 2218, height: 1440, fps: 60 });
    let default = Controller::new(NATIVE, 0).target();
    assert_eq!(default, Target { bitrate_bps: START_BITRATE, width: 3024, height: 1964, fps: 60 });
    assert_eq!(Controller::with_bitrate(NATIVE, 0, 5).target().bitrate_bps, MIN_BITRATE);
}

#[test]
fn congestion_cuts_the_bitrate_once_per_hold_period() {
    let mut c = start();
    assert_eq!(c.update(100, LATE).bitrate_bps, 8_000_000);
    assert_eq!(c.update(350, LATE).bitrate_bps, 8_000_000, "inside the hold period");
    assert_eq!(c.update(600, LATE).bitrate_bps, 6_400_000);
}

#[test]
fn backlog_alone_counts_and_missing_feedback_does_not() {
    let mut c = start();
    let silent = Signals { delay_p50_ms: None, backlog_ms: 150, used_bps: None };
    assert_eq!(c.update(100, silent).bitrate_bps, 10_000_000, "150 ms is the limit, not over it");
    let backed_up = Signals { delay_p50_ms: None, backlog_ms: 151, used_bps: None };
    assert_eq!(c.update(200, backed_up).bitrate_bps, 8_000_000);
    let at_limit = Signals { delay_p50_ms: Some(50), backlog_ms: 0, used_bps: None };
    assert_eq!(c.update(1_000, at_limit).bitrate_bps, 8_000_000);
}

#[test]
fn bitrate_rises_only_after_three_quiet_seconds_then_once_a_second() {
    let mut c = start();
    c.update(0, LATE);
    assert_eq!(run(&mut c, 250, 2_750, CALM).bitrate_bps, 8_000_000);
    assert_eq!(c.update(3_000, CALM).bitrate_bps, 8_640_000);
    assert_eq!(c.update(3_500, CALM).bitrate_bps, 8_640_000);
}

#[test]
fn bitrate_rises_slowly_near_the_rate_that_caused_congestion() {
    let mut c = start();
    c.update(0, LATE); // 10 Mbps was too much: now 8
    assert_eq!(c.update(3_000, CALM).bitrate_bps, 8_640_000, "far enough below: full step");
    // The next full step would pass 90% of 10 Mbps, so the steps become 2%.
    assert_eq!(c.update(4_000, CALM).bitrate_bps, 8_812_800);
    assert_eq!(c.update(5_000, CALM).bitrate_bps, 8_989_056);
    // Once clearly past the old limit without trouble, full steps again.
    let mut t = 6_000;
    while c.update(t, CALM).bitrate_bps <= 11_000_000 {
        t += 1_000;
    }
    let before = c.target().bitrate_bps as f64;
    let after = c.update(t + 1_000, CALM).bitrate_bps as f64;
    assert!((after / before - 1.08).abs() < 1e-6, "{before} -> {after}");
}

#[test]
fn the_congestion_point_is_forgotten_after_a_minute() {
    let mut c = start();
    c.update(0, LATE);
    c.update(3_000, CALM);
    assert_eq!(c.update(4_000, CALM).bitrate_bps, 8_812_800, "slow step while remembered");
    // A minute after the congestion the next step is a full one again.
    let before = c.update(59_500, CALM).bitrate_bps as f64;
    let after = c.update(60_500, CALM).bitrate_bps as f64;
    assert!(before < 11_000_000.0, "{before}");
    assert!((after / before - 1.08).abs() < 1e-6, "{before} -> {after}");
}

#[test]
fn bitrate_stays_inside_its_limits() {
    let mut c = start();
    assert_eq!(run(&mut c, 0, 60_000, LATE).bitrate_bps, MIN_BITRATE);
    let mut c = start();
    assert_eq!(run(&mut c, 0, 120_000, CALM).bitrate_bps, MAX_BITRATE);
}

#[test]
fn steps_down_after_a_second_under_the_rung() {
    let mut c = start();
    // 10 -> 8 -> 6.4 Mbps: under the 1440p rung's 8 Mbps from t=500.
    c.update(0, LATE);
    assert_eq!(c.update(500, LATE).height, 1440);
    assert_eq!(c.update(1_250, CALM).height, 1440, "only 750 ms under");
    let t = c.update(1_500, CALM);
    assert_eq!((t.width, t.height, t.fps), (1664, 1080, 60));
}

#[test]
fn a_brief_dip_does_not_step_down() {
    let mut c = start();
    c.set_ceiling(MaxRes::Native, 0);
    run(&mut c, 0, 12_000, CALM); // climbs past 12 Mbps * 1.2 and holds 5 s
    assert_eq!(c.target().height, 1964);
    let before = c.target().bitrate_bps;
    assert!(before as f64 * 0.8 >= 12_000_000.0, "one cut must stay on the rung: {before}");
    assert_eq!(c.update(12_250, LATE).height, 1964);
    assert_eq!(run(&mut c, 12_500, 14_000, CALM).height, 1964);
}

#[test]
fn steps_up_after_five_seconds_with_margin() {
    let mut c = start();
    // Native needs 12 Mbps * 1.2 = 14.4 Mbps, held for 5 s.
    let mut t = 0;
    while c.update(t, CALM).bitrate_bps < 14_400_000 {
        t += 250;
    }
    assert_eq!(c.target().height, 1440);
    assert_eq!(run(&mut c, t + 250, t + 4_750, CALM).height, 1440);
    assert_eq!(c.update(t + 5_000, CALM).height, 1964);
}

#[test]
fn the_step_up_timer_restarts_when_the_bitrate_falls_back() {
    let mut c = start();
    let mut t = 0;
    while c.update(t, CALM).bitrate_bps < 14_400_000 {
        t += 250;
    }
    run(&mut c, t + 250, t + 4_000, CALM);
    // Two cuts take the bitrate back under the 14.4 Mbps margin.
    c.update(t + 4_250, LATE);
    let cut = c.update(t + 4_750, LATE);
    assert!(cut.bitrate_bps < 14_400_000 && cut.bitrate_bps >= 12_000_000, "{cut:?}");
    assert_eq!(run(&mut c, t + 5_000, t + 7_500, CALM).height, 1440, "old timer must not count");
}

#[test]
fn sustained_congestion_walks_to_the_bottom_and_recovers() {
    let mut c = start();
    let low = run(&mut c, 0, 20_000, LATE);
    assert_eq!(low, Target { bitrate_bps: MIN_BITRATE, width: 1110, height: 720, fps: 15 });
    let high = run(&mut c, 20_250, 200_000, CALM);
    assert_eq!(high, Target { bitrate_bps: MAX_BITRATE, width: 3024, height: 1964, fps: 60 });
}

#[test]
fn rungs_are_visited_one_at_a_time() {
    let mut c = start();
    let mut seen = vec![(c.target().height, c.target().fps)];
    let mut t = 0;
    while t <= 20_000 {
        let target = c.update(t, LATE);
        if seen.last() != Some(&(target.height, target.fps)) {
            seen.push((target.height, target.fps));
        }
        t += 250;
    }
    assert_eq!(seen, [(1440, 60), (1080, 60), (1080, 30), (720, 30), (720, 15)]);
}

#[test]
fn a_fixed_ceiling_applies_at_once_and_holds() {
    let mut c = start();
    let t = c.set_ceiling(MaxRes::P720, 2_000);
    assert_eq!((t.width, t.height, t.fps), (1110, 720, 30));
    let t = run(&mut c, 0, 120_000, CALM);
    assert_eq!((t.height, t.fps, t.bitrate_bps), (720, 30, MAX_BITRATE));
}

#[test]
fn raising_the_ceiling_picks_the_rung_the_bitrate_reaches() {
    let mut c = start();
    c.set_ceiling(MaxRes::P720, 0);
    assert_eq!(c.set_ceiling(MaxRes::P1080, 0).height, 1080);
    assert_eq!(c.set_ceiling(MaxRes::Native, 0).height, 1440, "10 Mbps is under native's 12");
    run(&mut c, 0, 10_000, LATE);
    assert_eq!(c.target().bitrate_bps, MIN_BITRATE);
    let t = c.set_ceiling(MaxRes::Native, 0);
    assert_eq!((t.height, t.fps), (720, 15), "a low bitrate keeps the low rung");
}

#[test]
fn ceiling_rungs_for_each_setting() {
    assert_eq!(ceiling_rung(1964, MaxRes::Native, 500), 0);
    assert_eq!(ceiling_rung(1964, MaxRes::P1440, 0), 1);
    assert_eq!(ceiling_rung(1964, MaxRes::P1080, 0), 2);
    assert_eq!(ceiling_rung(1964, MaxRes::P720, 0), 4);
}

#[test]
fn auto_follows_the_viewer_window() {
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 0), 0, "unknown window allows native");
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 600), 4);
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 720), 4);
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 721), 2);
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 1080), 2);
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 1300), 1);
    assert_eq!(ceiling_rung(1964, MaxRes::Auto, 1441), 0);
    // A 1080p display: a 1080-pixel window needs the native size, not a "1080" rung.
    assert_eq!(ceiling_rung(1080, MaxRes::Auto, 1000), 0);
    assert_eq!(ceiling_rung(1080, MaxRes::Auto, 700), 4);
}

#[test]
fn another_display_keeps_the_viewers_setting() {
    let mut c = Controller::new((3024, 1964), 0);
    c.set_ceiling(MaxRes::P1080, 700);
    let t = c.set_native((3840, 2160));
    assert_eq!((t.width, t.height), (1920, 1080));
    // Auto goes by the window, and by whether the new display has more than that.
    c.set_ceiling(MaxRes::Auto, 1000);
    assert_eq!(c.set_native((1920, 1080)).height, 1080);
    assert_eq!(c.set_native((3024, 1964)).width, 1664);
}
