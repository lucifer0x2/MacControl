use super::*;

const MAX: u64 = 50_000_000;
const FLOOR: u64 = MIN_PACING_BPS;

#[test]
fn scattered_loss_leaves_the_rate_alone() {
    // 1% and 8% of a busy round.
    assert_eq!(next_rate(MAX, MAX, FLOOR, 990_000, 10_000), MAX);
    assert_eq!(next_rate(MAX, MAX, FLOOR, 920_000, 80_000), MAX);
}

#[test]
fn a_round_of_heavy_loss_lowers_it_and_quiet_rounds_bring_it_back() {
    let lowered = next_rate(MAX, MAX, FLOOR, 800_000, 200_000);
    assert_eq!(lowered, 40_000_000);
    let mut rate = lowered;
    let mut rounds = 0;
    while rate < MAX {
        rate = next_rate(rate, MAX, FLOOR, 500_000, 0);
        rounds += 1;
    }
    assert_eq!(rate, MAX);
    assert_eq!(rounds, 5, "back at the ceiling in half a second");
}

#[test]
fn a_few_lost_packets_in_a_quiet_round_do_not_count() {
    // 3 of 10 packets lost while almost nothing was sent.
    assert_eq!(next_rate(MAX, MAX, FLOOR, 8_400, 3_600), MAX);
}

#[test]
fn the_rate_never_goes_under_the_floor_or_over_the_ceiling() {
    let mut rate = MAX;
    for _ in 0..100 {
        rate = next_rate(rate, MAX, 30_000_000, 0, 1_000_000);
    }
    assert_eq!(rate, 30_000_000);
    assert_eq!(next_rate(MAX, MAX, 80_000_000, 0, 1_000_000), MAX);
}

fn controller(shared: &Arc<AtomicU64>, start: Instant) -> Box<dyn Controller> {
    factory(Algorithm::Ceiling, shared.clone(), MAX).build(start, 1200)
}

#[test]
fn the_controller_moves_the_shared_rate_once_per_round() {
    let shared = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let mut controller = controller(&shared, start);
    assert_eq!(shared.load(Relaxed), MAX);
    assert!(controller.window() > u32::MAX as u64, "QUIC's own pacing must stay off");
    controller.on_congestion_event(start + Duration::from_millis(10), start, false, 500_000);
    assert_eq!(shared.load(Relaxed), MAX, "not before the round is over");
    controller.on_congestion_event(start + Duration::from_millis(120), start, false, 500_000);
    assert_eq!(shared.load(Relaxed), 40_000_000);
}

#[test]
fn a_loss_episode_cannot_push_the_rate_under_what_the_stream_needs() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let fresh = |shared: &Arc<AtomicU64>| Ceiling {
        pacing_bps: shared.clone(),
        max_pacing_bps: MAX,
        round_started: start,
        acked: 0,
        lost: 0,
        delivered_bps: [0; DELIVERY_ROUNDS],
        rounds: 0,
    };
    // Two seconds in which everything is lost: nothing holds the rate up.
    let shared = Arc::new(AtomicU64::new(MAX));
    let mut ceiling = fresh(&shared);
    for step in 1..=20u64 {
        ceiling.account(at(step * 100), 0, 100_000);
    }
    assert_eq!(shared.load(Relaxed), MIN_PACING_BPS);

    // The same two seconds with a fifth lost while 20 Mbps (250 kB per
    // round) still arrives: the rate stays 1.5 times above that.
    let shared = Arc::new(AtomicU64::new(MAX));
    let mut ceiling = fresh(&shared);
    for step in 1..=20u64 {
        ceiling.account(at(step * 100), 250_000, 60_000);
    }
    assert_eq!(shared.load(Relaxed), 30_000_000);
}

#[test]
fn algorithm_names_parse() {
    assert_eq!(Algorithm::parse("ceiling"), Some(Algorithm::Ceiling));
    assert_eq!(Algorithm::parse("bbr"), Some(Algorithm::Bbr));
    assert_eq!(Algorithm::parse("reno"), None);
}
