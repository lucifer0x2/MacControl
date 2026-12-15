//! What became of the events that `delivery` posted: which window got them, and
//! how long after the check.

/// One event that was posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// Written on the event, from 1.
    pub number: i64,
    /// When its check was over. All times are in nanoseconds on the clock that
    /// all processes share.
    pub checked: u64,
    /// It only let go of something, which is done whoever is in front.
    pub lets_go: bool,
}

/// One event that the test app got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    pub window: u32,
    pub number: i64,
    pub at: u64,
}

impl Arrival {
    /// Reads a line of the test app, see `arrivals` there. `None` for any other
    /// line and for events that somebody else posted.
    pub fn read(line: &str) -> Option<Arrival> {
        let mut words = line.split_whitespace();
        if words.next() != Some("arrived") {
            return None;
        }
        let window = words.next()?.parse().ok()?;
        let _kind = words.next()?;
        let number = words.next()?.parse().ok().filter(|number| *number > 0)?;
        Some(Arrival { window, number, at: words.next()?.parse().ok()? })
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Tally {
    pub sent: usize,
    pub refused: usize,
    pub by_the_target: usize,
    pub by_another_window: usize,
    /// Not seen anywhere, so perhaps in a window of somebody else's.
    pub by_nobody: usize,
    /// Releases that did not come to the target: the focus went elsewhere while
    /// something was held.
    pub let_go_elsewhere: usize,
    times: Vec<u64>,
}

impl Tally {
    /// Counts one event. An error if it went where it should not, after which
    /// no other may be posted.
    pub fn count(&mut self, sent: &Sent, arrival: Option<Arrival>, target: u32) -> Result<(), String> {
        self.sent += 1;
        match arrival {
            Some(arrival) if arrival.window == target => {
                self.by_the_target += 1;
                self.times.push(arrival.at.saturating_sub(sent.checked));
                Ok(())
            }
            _ if sent.lets_go => {
                self.let_go_elsewhere += 1;
                Ok(())
            }
            Some(Arrival { window, .. }) => {
                self.by_another_window += 1;
                Err(format!("event {} reached window {window} and not {target}", sent.number))
            }
            None => {
                self.by_nobody += 1;
                Err(format!("event {} did not arrive in the test app", sent.number))
            }
        }
    }

    /// From the end of the check to the app's event loop, in microseconds.
    pub fn percentile(&self, percent: usize) -> Option<u64> {
        let mut times = self.times.clone();
        times.sort_unstable();
        Some(times.get(times.len().checked_sub(1)? * percent / 100)? / 1000)
    }

    pub fn report(&self) -> String {
        let time = |percent| self.percentile(percent).map_or("-".to_string(), |time| time.to_string());
        format!(
            "events sent: {}\nreceived by the target: {}\nreceived by any other window: {} (has to be 0)\n\
             not seen to arrive: {} (has to be 0)\nreleases that came elsewhere: {}\nrefused: {}\n\
             check to delivery, p50 / p99 in microseconds: {} / {}",
            self.sent,
            self.by_the_target,
            self.by_another_window,
            self.by_nobody,
            self.let_go_elsewhere,
            self.refused,
            time(50),
            time(99),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: u32 = 7;

    fn sent(number: i64, lets_go: bool) -> Sent {
        Sent { number, checked: 1_000_000, lets_go }
    }

    fn arrival(window: u32, number: i64, after: u64) -> Option<Arrival> {
        Some(Arrival { window, number, at: 1_000_000 + after })
    }

    #[test]
    fn only_numbered_arrivals_are_read() {
        let read = Arrival::read("arrived 7 key-down 12 345678");
        assert_eq!(read, Some(Arrival { window: 7, number: 12, at: 345_678 }));
        for line in [
            "did steal 1 50",
            "arrived 7 move 0 345678", // the user's own mouse
            "arrived 7 key-down 12",
            "arrived seven key-down 12 345678",
            "arrived 7 key-down -3 345678",
            "arrived -1 key-down 3 345678",
            "arrived",
            "",
        ] {
            assert_eq!(Arrival::read(line), None, "{line}");
        }
    }

    #[test]
    fn an_event_in_another_window_or_nowhere_ends_it() {
        let mut tally = Tally::default();
        assert_eq!(tally.count(&sent(1, false), arrival(TARGET, 1, 400_000), TARGET), Ok(()));
        let error = tally.count(&sent(2, false), arrival(9, 2, 400_000), TARGET).unwrap_err();
        assert_eq!(error, "event 2 reached window 9 and not 7");
        assert!(tally.count(&sent(3, false), None, TARGET).unwrap_err().contains("did not arrive"));
        assert_eq!((tally.sent, tally.by_the_target, tally.by_another_window, tally.by_nobody), (3, 1, 1, 1));
    }

    #[test]
    fn letting_go_may_come_anywhere_but_is_told() {
        let mut tally = Tally::default();
        for arrival in [arrival(TARGET, 1, 5), arrival(9, 1, 5), None] {
            assert_eq!(tally.count(&sent(1, true), arrival, TARGET), Ok(()));
        }
        assert_eq!((tally.by_the_target, tally.let_go_elsewhere, tally.by_another_window), (1, 2, 0));
    }

    #[test]
    fn the_times_are_those_of_what_arrived() {
        let mut tally = Tally::default();
        assert!(tally.report().ends_with("microseconds: - / -"));
        for number in 1..=100 {
            tally.count(&sent(number, false), arrival(TARGET, number, number as u64 * 1000), TARGET).unwrap();
        }
        assert_eq!((tally.percentile(50), tally.percentile(99)), (Some(50), Some(99)));
        assert!(tally.report().contains("sent: 100\n") && tally.report().ends_with("microseconds: 50 / 99"));
    }
}
