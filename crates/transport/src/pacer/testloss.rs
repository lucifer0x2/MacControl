//! For measurements only: throws away a share of the packets that arrive, as
//! if the path had lost them. Whatever travels in those packets is hit alike,
//! so two ways of sending can be compared under the same loss.
//!
//! `MACREMOTE_TEST_LOSS=PERCENT` loses that share of all packets;
//! `MACREMOTE_TEST_LOSS=PERCENT,PERIOD_MS,LENGTH_MS` only during the first
//! `LENGTH_MS` of every `PERIOD_MS`, which is how this path loses: in episodes.

use std::sync::Mutex;
use std::time::Instant;

const VARIABLE: &str = "MACREMOTE_TEST_LOSS";

pub struct TestLoss {
    percent: f64,
    /// `(period, length)` in milliseconds; `None` loses all the time.
    episodes: Option<(u64, u64)>,
    started: Instant,
    random: Mutex<u64>,
    /// With every packet lost in an episode (an outage): one past the last
    /// episode whose end was reported, see `drops`.
    reported: Mutex<u64>,
}

impl TestLoss {
    pub fn from_environment() -> Option<TestLoss> {
        let loss = Self::parse(&std::env::var(VARIABLE).ok()?)?;
        eprintln!("{VARIABLE}: losing {}% of arriving packets, episodes {:?}", loss.percent, loss.episodes);
        Some(loss)
    }

    fn parse(setting: &str) -> Option<TestLoss> {
        let numbers: Vec<f64> = setting.split(',').map(|part| part.trim().parse().ok()).collect::<Option<_>>()?;
        let episodes = match numbers[..] {
            [_] => None,
            [_, period, length] if period >= 1.0 && length >= 0.0 => Some((period as u64, length as u64)),
            _ => return None,
        };
        let percent = numbers[0];
        (percent > 0.0 && percent <= 100.0).then(|| TestLoss {
            percent,
            episodes,
            started: Instant::now(),
            random: Mutex::new(0x9E37_79B9_7F4A_7C15),
            reported: Mutex::new(0),
        })
    }

    /// Whether the packet that just arrived is thrown away.
    /// After an outage it also says how long the path stayed quiet: QUIC's
    /// probe timeout, not the outage, decides when the first packet comes.
    pub fn drops(&self) -> bool {
        let now_ms = self.started.elapsed().as_millis() as u64;
        if let Some((period, length)) = self.episodes.filter(|_| self.percent >= 100.0) {
            let (episode, into) = (now_ms / period, now_ms % period);
            let mut reported = self.reported.lock().unwrap();
            if into >= length && *reported <= episode {
                *reported = episode + 1;
                eprintln!("{VARIABLE}: first packet {} ms after outage {episode} ended", into - length);
            }
        }
        self.drops_at(now_ms)
    }

    fn drops_at(&self, now_ms: u64) -> bool {
        if self.episodes.is_some_and(|(period, length)| now_ms % period >= length) {
            return false;
        }
        let mut state = self.random.lock().unwrap();
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        ((*state % 1_000_000) as f64) < self.percent * 10_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(loss: &TestLoss, at_ms: u64) -> f64 {
        (0..20_000).filter(|_| loss.drops_at(at_ms)).count() as f64 / 20_000.0
    }

    #[test]
    fn a_plain_percentage_loses_that_share_all_the_time() {
        let loss = TestLoss::parse("5").unwrap();
        assert!((share(&loss, 0) - 0.05).abs() < 0.01);
        assert!((share(&loss, 123_456) - 0.05).abs() < 0.01);
    }

    #[test]
    fn episodes_lose_only_at_the_start_of_each_period() {
        let loss = TestLoss::parse("20, 10000, 1000").unwrap();
        assert!((share(&loss, 500) - 0.2).abs() < 0.02);
        assert_eq!(share(&loss, 1_000), 0.0);
        assert_eq!(share(&loss, 9_999), 0.0);
        assert!((share(&loss, 20_300) - 0.2).abs() < 0.02);
    }

    #[test]
    fn settings_that_make_no_sense_switch_it_off() {
        for setting in ["", "0", "abc", "101", "5,1000", "5,0,10", "5,1000,100,7"] {
            assert!(TestLoss::parse(setting).is_none(), "{setting:?}");
        }
    }
}
