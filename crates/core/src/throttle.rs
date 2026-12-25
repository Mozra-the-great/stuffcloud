//! Login throttling as a pure state machine (A-03, SPEC 6, ADR 0005 addendum "local accounts").
//!
//! A [`Rule`] counts failures of one key (a client address, a login name, ...). The first
//! [`Rule::free`] failures cost nothing. From then on every attempt has to wait: the wait
//! starts at [`Rule::base_ms`] after the last failure and doubles with every further failure,
//! up to [`Rule::max_ms`]. An attempt during the wait is refused without being checked, so it
//! costs the server no password hash and the attacker no information. A key that stays quiet
//! for [`Rule::window_ms`] after its last failure is forgotten.
//!
//! This is a backoff, not a lockout: however many failures a key collects, an attempt is
//! checked again once its wait is over, and the wait never exceeds [`Rule::max_ms`]. The
//! trade-off of the per-account rule (an attacker can keep an account waiting) is described in
//! the ADR; the `app` crate exempts a client address that logged in to that account before.
//!
//! Attempts that are being checked right now count too ([`Rule::wait_in_flight`]): while the
//! free failures are not used up, each running attempt takes one of them; beyond them, at most
//! one attempt of a key runs at a time. So however many requests arrive at once, a key never
//! gets more checks than one after another would (#145: without this, thousands of parallel
//! requests all passed the check before the first failure was counted).
//!
//! Times are Unix milliseconds; the arithmetic saturates.

/// The parameters of one throttle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    /// Failures that cost nothing.
    pub free: u32,
    /// The first wait (milliseconds), after failure number `free + 1`.
    pub base_ms: i64,
    /// The longest wait (milliseconds).
    pub max_ms: i64,
    /// A key quiet for this long after its last failure is forgotten (milliseconds).
    pub window_ms: i64,
}

/// What one key has done so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Failures {
    /// Failures counted (since the key was last forgotten).
    pub count: u32,
    /// Unix milliseconds of the last failure.
    pub last_at: i64,
}

/// The most doublings counted; `base_ms * 2^40` exceeds any sensible maximum.
const MAX_DOUBLINGS: u32 = 40;

impl Rule {
    /// The failures that still count at `now`: nothing once the window has passed. A last failure
    /// after `now` (the clock ran ahead and was corrected) counts as one at `now`, so the wait is
    /// never longer than [`Rule::delay_ms`]. Whoever keeps the failures has to keep this result
    /// too, or the wait starts again at every attempt until the clock has caught up (#331).
    #[must_use]
    pub fn current(&self, failures: Failures, now: i64) -> Failures {
        if now.saturating_sub(failures.last_at) >= self.window_ms {
            Failures {
                count: 0,
                last_at: 0,
            }
        } else {
            Failures {
                last_at: failures.last_at.min(now),
                ..failures
            }
        }
    }

    /// The wait after `count` failures (0 while they are free).
    #[must_use]
    pub fn delay_ms(&self, count: u32) -> i64 {
        let Some(over) = count.checked_sub(self.free).filter(|over| *over > 0) else {
            return 0;
        };
        let doublings = over.saturating_sub(1).min(MAX_DOUBLINGS);
        self.base_ms
            .saturating_mul(2_i64.saturating_pow(doublings))
            .min(self.max_ms)
    }

    /// How long an attempt at `now` still has to wait (milliseconds); `None` when it may be
    /// checked.
    #[must_use]
    pub fn wait(&self, failures: Failures, now: i64) -> Option<i64> {
        let failures = self.current(failures, now);
        let until = failures
            .last_at
            .saturating_add(self.delay_ms(failures.count));
        (now < until).then(|| until.saturating_sub(now))
    }

    /// How long an attempt at `now` has to wait while `in_flight` earlier attempts of the key
    /// are still being checked; `None` when it may be checked too.
    ///
    /// Each running attempt counts as a failure until it is decided. While the free failures
    /// last, every attempt that still finds one free may run; beyond them, an attempt runs only
    /// when nothing else of the key is running and the wait after the counted failures is over.
    /// The refused one is told to wait the delay its running predecessors would cause if they
    /// all failed (never shorter than the wait of the counted failures alone, as the delay
    /// grows with the count).
    #[must_use]
    pub fn wait_in_flight(&self, failures: Failures, in_flight: u32, now: i64) -> Option<i64> {
        if in_flight == 0 {
            return self.wait(failures, now);
        }
        let effective = self.current(failures, now).count.saturating_add(in_flight);
        (effective > self.free).then(|| self.delay_ms(effective))
    }

    /// The state after a failed attempt at `now`.
    #[must_use]
    pub fn fail(&self, failures: Failures, now: i64) -> Failures {
        let failures = self.current(failures, now);
        Failures {
            count: failures.count.saturating_add(1),
            last_at: now,
        }
    }

    /// Whether the key can be forgotten at `now` (nothing would change if it were).
    #[must_use]
    pub const fn is_stale(&self, failures: Failures, now: i64) -> bool {
        now.saturating_sub(failures.last_at) >= self.window_ms
    }
}

/// A request pace: a sustained rate with a burst, for keys that must not be slowed down by
/// failures but by volume (the requests of one API token, A-08). It is the generic cell rate
/// algorithm: a key's whole state is one time, its *theoretical arrival time* (`tat`), the
/// moment by which every request it made so far would have been spent at the sustained rate.
/// A request at `now` is admitted when that moment, plus one more interval, lies at most
/// `burst` intervals ahead of `now`; it then moves the moment by one interval. A key that has
/// been quiet catches up, but never collects more than `burst` requests in reserve.
/// A moment further ahead than `burst` intervals comes from a clock that was set back since; it
/// counts as `burst` intervals ([`Pace::current`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Milliseconds per request at the sustained rate (100 means 10 requests a second).
    pub interval_ms: i64,
    /// How many requests may come at once after a quiet time.
    pub burst: i64,
}

impl Pace {
    /// The latest theoretical arrival time that a request at `now` can leave behind.
    fn limit(&self, now: i64) -> i64 {
        now.saturating_add(self.interval_ms.saturating_mul(self.burst))
    }

    /// The state `tat` as it counts at `now`: never further ahead than a spent burst. Whoever
    /// keeps the state has to keep this one, also when [`Pace::admit`] refuses: otherwise a key
    /// that was busy before the clock was set back waits until the clock has caught up (#337).
    #[must_use]
    pub fn current(&self, tat: i64, now: i64) -> i64 {
        tat.min(self.limit(now))
    }

    /// Admits a request at `now` for a key whose theoretical arrival time is `tat` (0 for a
    /// new key).
    ///
    /// # Errors
    ///
    /// The wait in milliseconds until the request would be admitted, at most one interval; the
    /// state is [`Pace::current`] then.
    pub fn admit(&self, tat: i64, now: i64) -> Result<i64, i64> {
        self.admit_cost(tat, now, self.interval_ms)
    }

    /// As [`Pace::admit`], for a request that costs `cost_ms` instead of one interval: requests of several kinds share one
    /// budget. One that costs more than the whole burst is never admitted.
    ///
    /// # Errors
    ///
    /// As [`Pace::admit`]; the wait is at most `cost_ms`.
    pub fn admit_cost(&self, tat: i64, now: i64, cost_ms: i64) -> Result<i64, i64> {
        let limit = self.limit(now);
        let next = self.current(tat, now).max(now).saturating_add(cost_ms);
        if next > limit {
            Err(next.saturating_sub(limit))
        } else {
            Ok(next)
        }
    }

    /// Whether a key with this state can be forgotten at `now` (it would start fresh anyway).
    #[must_use]
    pub const fn is_idle(&self, tat: i64, now: i64) -> bool {
        tat <= now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: Rule = Rule {
        free: 3,
        base_ms: 1000,
        max_ms: 8000,
        window_ms: 60_000,
    };

    fn after(count: u32, last_at: i64) -> Failures {
        Failures { count, last_at }
    }

    #[test]
    fn free_failures_never_wait() {
        let mut state = Failures::default();
        for n in 1..=3 {
            state = RULE.fail(state, 100);
            assert_eq!(state, after(n, 100));
            assert_eq!(RULE.wait(state, 100), None, "{n}");
        }
        state = RULE.fail(state, 100);
        assert_eq!(RULE.wait(state, 100), Some(1000));
        assert_eq!(RULE.wait(state, 1099), Some(1));
        assert_eq!(RULE.wait(state, 1100), None);
    }

    #[test]
    fn free_failures_do_not_wait_even_when_the_clock_steps_back() {
        assert_eq!(RULE.wait(after(3, 100), 50), None);
        assert_eq!(RULE.current(after(3, 100), 50), after(3, 50));
        assert_eq!(RULE.current(after(3, 100), 100), after(3, 100));
        assert_eq!(RULE.current(after(3, 100), 101), after(3, 100));
    }

    /// #331: failures booked while the clock ran ahead never make anybody wait longer than the rule
    /// says.
    #[test]
    fn a_clock_that_stepped_back_does_not_lengthen_a_wait() {
        for back in [50, 0, -1_000_000_000] {
            assert_eq!(RULE.wait(after(4, 100), back), Some(1000), "{back}");
            assert_eq!(RULE.wait(after(9, 100), back), Some(8000), "{back}");
            assert_eq!(RULE.fail(after(4, 100), back), after(5, back), "{back}");
        }
        // Kept as a failure at the corrected time, it runs down like any other.
        let kept = RULE.current(after(4, 100_000), 50);
        assert_eq!(RULE.wait(kept, 1049), Some(1));
        assert_eq!(RULE.wait(kept, 1050), None);
    }

    #[test]
    fn the_wait_doubles_up_to_the_maximum() {
        assert_eq!(RULE.delay_ms(0), 0);
        assert_eq!(RULE.delay_ms(3), 0);
        assert_eq!(RULE.delay_ms(4), 1000);
        assert_eq!(RULE.delay_ms(5), 2000);
        assert_eq!(RULE.delay_ms(6), 4000);
        assert_eq!(RULE.delay_ms(7), 8000);
        assert_eq!(RULE.delay_ms(8), 8000);
        assert_eq!(RULE.delay_ms(u32::MAX), 8000);
        let huge = Rule {
            max_ms: i64::MAX,
            ..RULE
        };
        assert_eq!(huge.delay_ms(44), 1000 * (1 << 40));
        assert_eq!(huge.delay_ms(u32::MAX), 1000 * (1 << 40));
        let giant = Rule {
            base_ms: i64::MAX / 2,
            ..huge
        };
        assert_eq!(giant.delay_ms(6), i64::MAX);
    }

    #[test]
    fn a_quiet_key_is_forgotten() {
        let state = after(10, 1_000);
        assert_eq!(RULE.current(state, 60_999), state);
        assert_eq!(RULE.current(state, 61_000), Failures::default());
        assert!(!RULE.is_stale(state, 60_999));
        assert!(RULE.is_stale(state, 61_000));
        assert_eq!(RULE.wait(state, 61_000), None);
        assert_eq!(RULE.fail(state, 61_000), after(1, 61_000));
        assert_eq!(RULE.fail(state, 60_999), after(11, 60_999));
    }

    #[test]
    fn running_attempts_take_the_free_failures_first() {
        // Nothing running: the plain rule.
        assert_eq!(RULE.wait_in_flight(after(2, 100), 0, 100), None);
        assert_eq!(RULE.wait_in_flight(after(4, 100), 0, 100), Some(1000));
        // While free failures remain, every running attempt takes one: with 1 counted and 2
        // running the third free one is still there, with 3 running it is not.
        assert_eq!(RULE.wait_in_flight(after(1, 100), 2, 100), None);
        assert_eq!(RULE.wait_in_flight(after(0, 100), 3, 100), None);
        assert_eq!(RULE.wait_in_flight(after(1, 100), 3, 100), Some(1000));
        assert_eq!(RULE.wait_in_flight(after(0, 0), 4, 100), Some(1000));
        // Beyond them only one runs at a time, even after the wait of the counted failures.
        assert_eq!(RULE.wait(after(4, 100), 1100), None);
        assert_eq!(RULE.wait_in_flight(after(4, 100), 1, 1100), Some(2000));
        assert_eq!(RULE.wait_in_flight(after(4, 100), 2, 1100), Some(4000));
        // The answer is the delay after the running ones, which covers the remaining wait.
        assert_eq!(RULE.wait(after(4, 0), 990), Some(10));
        assert_eq!(RULE.wait_in_flight(after(4, 0), 1, 990), Some(2000));
        assert_eq!(RULE.wait_in_flight(after(6, 100), 1, 200), Some(8000));
        // A forgotten key starts again with its free failures.
        assert_eq!(RULE.wait_in_flight(after(9, 100), 3, 60_100), None);
        assert_eq!(RULE.wait_in_flight(after(9, 100), 4, 60_100), Some(1000));
        assert_eq!(
            RULE.wait_in_flight(after(u32::MAX, 0), u32::MAX, 10),
            Some(8000)
        );
    }

    #[test]
    fn saturates() {
        let state = after(u32::MAX, i64::MAX);
        assert_eq!(RULE.fail(state, i64::MAX), after(u32::MAX, i64::MAX));
        assert_eq!(RULE.wait(after(5, i64::MAX - 10), i64::MAX - 10), Some(10));
        assert_eq!(
            RULE.current(after(1, i64::MIN), i64::MAX),
            Failures::default()
        );
    }

    const PACE: Pace = Pace {
        interval_ms: 100,
        burst: 3,
    };

    #[test]
    fn a_pace_admits_a_burst_then_the_sustained_rate() {
        let now = 10_000;
        let first = PACE.admit(0, now).unwrap();
        assert_eq!(first, now + 100);
        let second = PACE.admit(first, now).unwrap();
        let third = PACE.admit(second, now).unwrap();
        assert_eq!(third, now + 300);
        // The burst is used up: the next request waits one interval.
        assert_eq!(PACE.admit(third, now), Err(100));
        assert_eq!(PACE.admit(third, now + 99), Err(1));
        assert_eq!(PACE.admit(third, now + 100), Ok(now + 400));
        // A refused request changes nothing; a quiet key catches up, but only to the burst.
        assert_eq!(PACE.admit(third, now + 10_000), Ok(now + 10_100));
    }

    #[test]
    fn a_pace_of_one_request_per_interval() {
        let single = Pace {
            interval_ms: 1000,
            burst: 1,
        };
        assert_eq!(single.admit(0, 5000), Ok(6000));
        assert_eq!(single.admit(6000, 5000), Err(1000));
        assert_eq!(single.admit(6000, 5999), Err(1));
        assert_eq!(single.admit(6000, 6000), Ok(7000));
    }

    /// #503: small and large requests from one budget.
    #[test]
    fn requests_of_different_cost_share_a_budget() {
        let now = 10_000;
        // Two whole requests and four of a quarter.
        let mut tat = PACE.admit(PACE.admit(0, now).unwrap(), now).unwrap();
        for spent in [225, 250, 275, 300] {
            tat = PACE.admit_cost(tat, now, 25).unwrap();
            assert_eq!(tat, now + spent);
        }
        assert_eq!(PACE.admit_cost(tat, now, 25), Err(25));
        assert_eq!(PACE.admit(tat, now), Err(100));
        assert_eq!(PACE.admit_cost(tat, now + 24, 25), Err(1));
        assert_eq!(PACE.admit_cost(tat, now + 25, 25), Ok(now + 325));
        assert_eq!(PACE.admit_cost(0, now, 300), Ok(now + 300));
        assert_eq!(PACE.admit_cost(0, now, 301), Err(1));
    }

    #[test]
    fn pace_state_ages_out_and_saturates() {
        assert!(PACE.is_idle(100, 100));
        assert!(PACE.is_idle(99, 100));
        assert!(!PACE.is_idle(101, 100));
        assert_eq!(PACE.admit(i64::MAX, i64::MAX), Ok(i64::MAX));
        // A state from before the clock was set back waits one interval, not for the clock (#337).
        assert_eq!(PACE.admit(i64::MAX, 0), Err(100));
        assert_eq!(PACE.current(i64::MAX, 0), 300);
        assert_eq!(PACE.current(301, 0), 300);
        assert_eq!(PACE.current(300, 0), 300);
        assert_eq!(PACE.current(299, 0), 299);
        assert_eq!(PACE.admit(PACE.current(i64::MAX, 0), 99), Err(1));
        assert_eq!(PACE.admit(PACE.current(i64::MAX, 0), 100), Ok(400));
        let huge = Pace {
            interval_ms: i64::MAX,
            burst: i64::MAX,
        };
        assert_eq!(huge.admit(0, 0), Ok(i64::MAX));
    }
}
