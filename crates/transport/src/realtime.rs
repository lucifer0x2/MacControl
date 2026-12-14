//! Precise waiting on macOS.
//!
//! An ordinary thread's timers are coalesced: measured on the host Mac, a 1 ms
//! sleep took 1.5 ms in a LaunchAgent and 9 ms in a process started over ssh,
//! and no quality-of-service class changed that. A thread with the
//! time-constraint (real-time) policy woke within 15 to 30 microseconds of
//! its deadline in both, at about 5% of a core for 5000 wake-ups a second.

use std::time::Duration;

#[repr(C)]
struct TimeConstraintPolicy {
    period: u32,
    computation: u32,
    constraint: u32,
    preemptible: u32,
}

#[repr(C)]
struct TimebaseInfo {
    numer: u32,
    denom: u32,
}

const THREAD_TIME_CONSTRAINT_POLICY: u32 = 2;
const TIME_CONSTRAINT_POLICY_COUNT: u32 = 4;
/// CPU time one wake-up needs, and how soon after waking it must have had it.
const COMPUTATION: Duration = Duration::from_micros(50);
const CONSTRAINT: Duration = Duration::from_micros(200);

extern "C" {
    fn thread_policy_set(thread: u32, flavor: u32, info: *const TimeConstraintPolicy, count: u32) -> i32;
    fn mach_thread_self() -> u32;
    fn mach_timebase_info(info: *mut TimebaseInfo) -> i32;
    fn mach_absolute_time() -> u64;
    fn mach_wait_until(deadline: u64) -> i32;
}

/// The machine's tick counter, with conversion from durations.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    numer: u64,
    denom: u64,
}

impl Clock {
    pub fn new() -> Clock {
        let mut info = TimebaseInfo { numer: 0, denom: 0 };
        // SAFETY: `info` is a valid place for the result.
        unsafe { mach_timebase_info(&mut info) };
        Clock { numer: info.numer.max(1) as u64, denom: info.denom.max(1) as u64 }
    }

    /// Now, in ticks.
    pub fn now(&self) -> u64 {
        // SAFETY: no arguments, no side effects.
        unsafe { mach_absolute_time() }
    }

    pub fn ticks(&self, duration: Duration) -> u64 {
        (duration.as_nanos() as u64).saturating_mul(self.denom) / self.numer
    }

    /// Blocks until the tick counter reaches `deadline`.
    pub fn wait_until(&self, deadline: u64) {
        // SAFETY: plain blocking call; an interrupted wait just returns early.
        unsafe { mach_wait_until(deadline) };
    }

    /// Gives the calling thread the time-constraint policy. Returns whether
    /// the system accepted it; without it waits are only as good as ordinary
    /// timers.
    pub fn make_current_thread_precise(&self) -> bool {
        let policy = TimeConstraintPolicy {
            period: 0,
            computation: self.ticks(COMPUTATION) as u32,
            constraint: self.ticks(CONSTRAINT) as u32,
            preemptible: 1,
        };
        // SAFETY: a valid policy structure of the stated length, for this thread.
        unsafe {
            thread_policy_set(mach_thread_self(), THREAD_TIME_CONSTRAINT_POLICY, &policy, TIME_CONSTRAINT_POLICY_COUNT)
                == 0
        }
    }
}

impl Default for Clock {
    fn default() -> Self {
        Clock::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_follow_real_time() {
        let clock = Clock::new();
        let (start, wall) = (clock.now(), std::time::Instant::now());
        clock.wait_until(start + clock.ticks(Duration::from_millis(5)));
        let waited = wall.elapsed();
        assert!(waited >= Duration::from_millis(5), "{waited:?}");
        assert!(clock.now() - start >= clock.ticks(Duration::from_millis(5)));
    }

    #[test]
    fn the_system_accepts_the_precise_policy() {
        assert!(std::thread::spawn(|| Clock::new().make_current_thread_precise()).join().unwrap());
    }

    /// The median, as any single wake-up can be held up by something else.
    #[test]
    #[ignore = "needs a Mac of its own: a virtual machine is itself made to wait"]
    fn hw_a_precise_thread_wakes_close_to_its_deadline() {
        let late = std::thread::spawn(|| {
            let clock = Clock::new();
            assert!(clock.make_current_thread_precise());
            let step = clock.ticks(Duration::from_micros(500));
            let mut late: Vec<u64> = (0..41)
                .map(|_| {
                    let deadline = clock.now() + step;
                    clock.wait_until(deadline);
                    clock.now() - deadline
                })
                .collect();
            late.sort_unstable();
            late[late.len() / 2] as f64 / clock.ticks(Duration::from_micros(1)).max(1) as f64
        })
        .join()
        .unwrap();
        // Measured on an M3 Pro: at most 25 us with the policy, 128 us or more without.
        assert!(late < 80.0, "woke {late:.0} us late");
    }
}
