//! Rate limit for log lines that a client can trigger at will.
//!
//! Every refused cross-site request is worth a log line for an operator, but a client that
//! sends a million of them must not fill the disk or the log pipeline (#135). A
//! [`LogSampler`] lets one line through per interval and counts what it held back; the next
//! line that gets through says how many were suppressed. The exact number of refusals is in
//! the metrics (`stuffcloud_auth_rejections_total`), the log is for the first look.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Lets one log line through per interval.
#[derive(Debug)]
pub struct LogSampler {
    interval: Duration,
    state: Mutex<SamplerState>,
}

#[derive(Debug, Default)]
struct SamplerState {
    /// When the last line got through; `None` before the first.
    last: Option<Instant>,
    /// Lines held back since then.
    suppressed: u64,
}

impl LogSampler {
    /// A sampler that admits the first line and then at most one per `interval`.
    #[must_use]
    pub const fn new(interval: Duration) -> Self {
        Self {
            interval,
            state: Mutex::new(SamplerState {
                last: None,
                suppressed: 0,
            }),
        }
    }

    /// Whether a line may be logged now. `Some(n)` means yes, and `n` lines were suppressed
    /// since the last one that got through; `None` means no (and counts it).
    pub fn admit(&self) -> Option<u64> {
        self.admit_at(Instant::now())
    }

    /// What was held back since the last line, when there is something and a line about it is due: at
    /// the end of the interval, or `at_once`. It starts a new interval like [`LogSampler::admit`], and
    /// counts nothing itself, so the number does not wait for the next event, which may never come
    /// (#395).
    pub fn flush(&self, at_once: bool) -> Option<u64> {
        self.flush_at(at_once, Instant::now())
    }

    /// [`LogSampler::flush`] at a given time (for tests).
    pub fn flush_at(&self, at_once: bool, now: Instant) -> Option<u64> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let due = at_once
            || state
                .last
                .is_none_or(|last| now.saturating_duration_since(last) >= self.interval);
        if state.suppressed == 0 || !due {
            return None;
        }
        state.last = Some(now);
        Some(std::mem::take(&mut state.suppressed))
    }

    /// [`LogSampler::admit`] at a given time (for tests).
    pub fn admit_at(&self, now: Instant) -> Option<u64> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let due = state
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= self.interval);
        if due {
            state.last = Some(now);
            Some(std::mem::take(&mut state.suppressed))
        } else {
            state.suppressed = state.suppressed.saturating_add(1);
            None
        }
    }
}

/// How long a [`KeyedLimiter`] admits nothing after the first event that could not be recorded.
pub const FIRST_PAUSE: Duration = Duration::from_secs(5);

/// What a [`KeyedLimiter`] says about an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// It is recorded.
    Admitted,
    /// One of its key was recorded within the interval: this one is not missing.
    Repeated,
    /// Nothing is recorded now, because an event could not be. This one may be one that nobody finds
    /// later.
    Paused,
    /// The table is full of other keys, so this new one is not recorded, and nobody finds it later.
    Full,
}

impl Admission {
    /// Whether the event is missing from the record.
    #[must_use]
    pub const fn is_gap(self) -> bool {
        matches!(self, Self::Paused | Self::Full)
    }
}

/// Lets one event per key through per interval, with bounded memory.
///
/// The audit log records an account that is refused again and again (A-07), but an account
/// that hammers a forbidden route must not turn every request into a database write. A
/// [`KeyedLimiter`] admits the first event of a key and then one per interval; keys whose
/// interval has passed are forgotten when the table is full, and when it is still full after
/// that a new key is not admitted (the metrics still count the refusal).
///
/// An event that could not be recorded gives its key back ([`KeyedLimiter::failed`]), so the next one
/// of that key is recorded and not lost for an interval. The write that failed may have waited seconds
/// for a lock with the one connection in its hands, so the limiter then pauses for **every** key: for
/// [`FIRST_PAUSE`], after which one event is admitted as a try, then for twice as long, and so on up to
/// the interval. While nothing can be recorded there is thus one try per pause in total, whatever the
/// number of keys, and in the long run one per interval (#367). The first event that is recorded
/// ([`KeyedLimiter::succeeded`]) ends the pauses.
#[derive(Debug)]
pub struct KeyedLimiter<K> {
    interval: Duration,
    capacity: usize,
    state: Mutex<LimiterState<K>>,
}

#[derive(Debug)]
struct LimiterState<K> {
    /// When each key was admitted last.
    last: HashMap<K, Instant>,
    /// Set from the first failure until the next success.
    pause: Option<Pause>,
}

#[derive(Debug, Clone, Copy)]
struct Pause {
    since: Instant,
    length: Duration,
}

impl Pause {
    fn holds(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < self.length
    }
}

impl<K: Eq + Hash> KeyedLimiter<K> {
    /// A limiter that admits each key once per `interval` and remembers at most `capacity`
    /// keys.
    #[must_use]
    pub fn new(interval: Duration, capacity: usize) -> Self {
        Self {
            interval,
            capacity,
            state: Mutex::new(LimiterState {
                last: HashMap::new(),
                pause: None,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, LimiterState<K>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether an event for `key` may be recorded now.
    pub fn admit(&self, key: K) -> bool {
        self.ask(key) == Admission::Admitted
    }

    /// [`KeyedLimiter::admit`] at a given time (for tests).
    pub fn admit_at(&self, key: K, now: Instant) -> bool {
        self.ask_at(key, now) == Admission::Admitted
    }

    /// [`KeyedLimiter::admit`], with the reason when it is not.
    pub fn ask(&self, key: K) -> Admission {
        self.ask_at(key, Instant::now())
    }

    /// [`KeyedLimiter::ask`] at a given time (for tests).
    pub fn ask_at(&self, key: K, now: Instant) -> Admission {
        let interval = self.interval;
        let fresh = |last: &Instant| now.saturating_duration_since(*last) < interval;
        let mut state = self.state();
        if state.last.get(&key).is_some_and(fresh) {
            return Admission::Repeated;
        }
        if state.pause.is_some_and(|pause| pause.holds(now)) {
            return Admission::Paused;
        }
        // A key of its own that is no longer fresh goes too, and so makes room for itself.
        if state.last.len() >= self.capacity {
            state.last.retain(|_key, last| fresh(last));
            if state.last.len() >= self.capacity {
                return Admission::Full;
            }
        }
        // This event is the one try after the pause; the next pause begins with it, so nobody else
        // tries at the same time.
        if let Some(pause) = &mut state.pause {
            pause.since = now;
            pause.length = pause.length.saturating_mul(2).min(interval);
        }
        let _previous = state.last.insert(key, now);
        Admission::Admitted
    }

    /// The event admitted for `key` could not be recorded: the key is free again, after the pause.
    pub fn failed(&self, key: &K) {
        self.failed_at(key, Instant::now());
    }

    /// [`KeyedLimiter::failed`] at a given time (for tests).
    pub fn failed_at(&self, key: &K, now: Instant) {
        let mut state = self.state();
        let _admitted = state.last.remove(key);
        // A pause that runs already began with the try that failed now, or before this event.
        let _pause = state.pause.get_or_insert(Pause {
            since: now,
            length: FIRST_PAUSE,
        });
    }

    /// An admitted event was recorded: the pauses after a failure are over. Whether there were any.
    pub fn succeeded(&self) -> bool {
        self.state().pause.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: Duration = Duration::from_secs(10);

    #[test]
    fn the_first_line_and_then_one_per_interval() {
        let sampler = LogSampler::new(INTERVAL);
        let start = Instant::now();
        assert_eq!(sampler.admit_at(start), Some(0));
        assert_eq!(sampler.admit_at(start), None);
        assert_eq!(sampler.admit_at(start + Duration::from_secs(9)), None);
        assert_eq!(
            sampler.admit_at(
                (start + INTERVAL)
                    .checked_sub(Duration::from_millis(1))
                    .unwrap()
            ),
            None
        );
        // Exactly one interval later the next line gets through and reports what was held back.
        assert_eq!(sampler.admit_at(start + INTERVAL), Some(3));
        assert_eq!(sampler.admit_at(start + INTERVAL), None);
        assert_eq!(sampler.admit_at(start + INTERVAL * 2), Some(1));
        assert_eq!(sampler.admit_at(start + INTERVAL * 5), Some(0));
    }

    #[test]
    fn a_clock_that_moves_back_never_admits() {
        let sampler = LogSampler::new(INTERVAL);
        let start = Instant::now() + INTERVAL * 3;
        assert_eq!(sampler.admit_at(start), Some(0));
        assert_eq!(
            sampler.admit_at(start.checked_sub(INTERVAL * 2).unwrap()),
            None
        );
    }

    #[test]
    fn a_flood_logs_a_bounded_number_of_lines() {
        let sampler = LogSampler::new(INTERVAL);
        let start = Instant::now();
        let admitted = (0_u32..10_000)
            .filter(|millisecond| {
                sampler
                    .admit_at(start + Duration::from_millis(u64::from(*millisecond)))
                    .is_some()
            })
            .count();
        // Ten seconds of requests: the first line, and one at the 10 s mark.
        assert_eq!(admitted, 1);
    }

    #[test]
    fn the_real_clock_admits_the_first_line() {
        let sampler = LogSampler::new(INTERVAL);
        assert_eq!(sampler.admit(), Some(0));
        assert_eq!(sampler.admit(), None);
    }

    #[test]
    fn a_key_is_admitted_once_per_interval() {
        let limiter = KeyedLimiter::new(INTERVAL, 8);
        let start = Instant::now();
        assert!(limiter.admit_at("a", start));
        assert!(!limiter.admit_at("a", start));
        assert!(
            !limiter.admit_at(
                "a",
                (start + INTERVAL)
                    .checked_sub(Duration::from_millis(1))
                    .unwrap()
            )
        );
        // Another key is independent.
        assert!(limiter.admit_at("b", start));
        // Exactly one interval later the key is admitted again, once.
        assert!(limiter.admit_at("a", start + INTERVAL));
        assert!(!limiter.admit_at("a", start + INTERVAL));
        assert!(limiter.admit_at("a", start + INTERVAL * 2));
    }

    #[test]
    fn a_clock_that_moves_back_never_admits_a_known_key() {
        let limiter = KeyedLimiter::new(INTERVAL, 8);
        let start = Instant::now() + INTERVAL * 3;
        assert!(limiter.admit_at(1, start));
        assert!(!limiter.admit_at(1, start.checked_sub(INTERVAL * 2).unwrap()));
    }

    #[test]
    fn the_table_never_grows_past_its_capacity() {
        let limiter = KeyedLimiter::new(INTERVAL, 3);
        let start = Instant::now();
        for key in 0..3 {
            assert!(limiter.admit_at(key, start));
        }
        // Full of fresh keys: a new key is refused, a known one is still rate limited.
        assert!(!limiter.admit_at(3, start + Duration::from_secs(1)));
        assert!(!limiter.admit_at(0, start + Duration::from_secs(1)));
        // Once the old keys are stale, room is made for the new one.
        assert!(limiter.admit_at(3, start + INTERVAL));
        assert_eq!(limiter.state().last.len(), 1);
        assert!(limiter.admit_at(4, start + INTERVAL));
        assert!(limiter.admit_at(5, start + INTERVAL));
        assert!(!limiter.admit_at(6, start + INTERVAL));
        assert_eq!(limiter.state().last.len(), 3);
    }

    #[test]
    fn an_expired_key_is_replaced_in_place_when_the_table_is_full() {
        let limiter = KeyedLimiter::new(INTERVAL, 2);
        let start = Instant::now();
        assert!(limiter.admit_at("a", start));
        assert!(limiter.admit_at("b", start + Duration::from_secs(5)));
        // "a" is stale and "b" is not: "a" comes back without evicting "b".
        assert!(limiter.admit_at("a", start + INTERVAL));
        assert!(!limiter.admit_at("b", start + INTERVAL));
        assert_eq!(limiter.state().last.len(), 2);
    }

    const MINUTE: Duration = Duration::from_mins(1);

    fn just_before(at: Instant) -> Instant {
        at.checked_sub(Duration::from_millis(1)).unwrap()
    }

    /// #367: a failed write used up the interval of its key. It is free again after the first pause.
    #[test]
    fn an_event_that_was_not_recorded_gives_its_key_back() {
        let limiter = KeyedLimiter::new(MINUTE, 8);
        let start = Instant::now();
        assert!(limiter.admit_at("a", start));
        assert!(limiter.admit_at("b", start));
        // The write of "a" waited for a lock meanwhile: the pause counts from its end.
        let failed = start + Duration::from_secs(5);
        limiter.failed_at(&"a", failed);
        let over = failed + FIRST_PAUSE;
        assert!(!limiter.admit_at("a", failed));
        assert!(!limiter.admit_at("a", just_before(over)));
        // "b" was recorded and keeps its interval.
        assert!(!limiter.admit_at("b", over));
        assert!(limiter.admit_at("a", over));
        assert!(limiter.succeeded());
        assert!(!limiter.admit_at("a", over));
        assert!(!limiter.admit_at("a", just_before(over + MINUTE)));
        assert!(limiter.admit_at("a", over + MINUTE));
    }

    /// #367: a write that keeps failing may hold the one connection for seconds each time. All keys
    /// together get one try per pause, and the pause grows to the interval.
    #[test]
    fn what_keeps_failing_is_tried_once_per_growing_pause_in_total() {
        let limiter = KeyedLimiter::new(MINUTE, 1000);
        let mut at = Instant::now();
        assert!(limiter.admit_at(0, at));
        limiter.failed_at(&0, at);
        let mut key = 0;
        for pause in [5, 10, 20, 40, 60, 60, 60] {
            let over = at + Duration::from_secs(pause);
            for _ in 0..3 {
                key += 1;
                assert!(!limiter.admit_at(key, at), "{pause}");
                assert!(!limiter.admit_at(key, just_before(over)), "{pause}");
            }
            assert!(limiter.admit_at(key, over), "{pause}");
            // The try is running: nobody else gets one. Its failure starts no pause of its own.
            assert!(!limiter.admit_at(-key, over), "{pause}");
            limiter.failed_at(&key, over + Duration::from_secs(5));
            at = over;
        }
        // The first one that is recorded ends it, and the next failure starts from the beginning.
        assert!(limiter.succeeded());
        assert!(limiter.admit_at(-1, at));
        assert!(limiter.admit_at(-2, at));
        limiter.failed_at(&-1, at);
        assert!(!limiter.admit_at(-1, just_before(at + FIRST_PAUSE)));
        assert!(limiter.admit_at(-1, at + FIRST_PAUSE));
    }

    /// A key that is not due takes no try from those that are.
    #[test]
    fn only_an_admitted_event_uses_up_the_try() {
        let limiter = KeyedLimiter::new(MINUTE, 2);
        let start = Instant::now();
        assert!(limiter.admit_at("recorded", start));
        assert!(limiter.admit_at("a", start));
        limiter.failed_at(&"a", start);
        let over = start + FIRST_PAUSE;
        assert!(!limiter.admit_at("recorded", over));
        assert!(limiter.admit_at("a", over));
        // Nor does a new key that finds the table full.
        let over = over + FIRST_PAUSE * 2;
        assert!(!limiter.admit_at("b", over));
        limiter.failed_at(&"a", over);
        assert!(limiter.admit_at("b", over));
    }

    /// #383, #395: whoever is refused during a pause, or finds the table full, may be missing from the
    /// record; a key that had its turn is not, a pause or not.
    #[test]
    fn a_refusal_says_whether_the_event_is_missing() {
        let limiter = KeyedLimiter::new(MINUTE, 2);
        let start = Instant::now();
        assert_eq!(limiter.ask_at("a", start), Admission::Admitted);
        assert_eq!(limiter.ask_at("a", start), Admission::Repeated);
        assert_eq!(limiter.ask_at("b", start), Admission::Admitted);
        assert_eq!(limiter.ask_at("c", start), Admission::Full);
        limiter.failed_at(&"b", start);
        let over = start + FIRST_PAUSE;
        assert_eq!(limiter.ask_at("a", start), Admission::Repeated);
        for key in ["b", "c"] {
            assert_eq!(limiter.ask_at(key, start), Admission::Paused);
            assert_eq!(limiter.ask_at(key, just_before(over)), Admission::Paused);
        }
        assert_eq!(limiter.ask_at("b", over), Admission::Admitted);
        assert!(limiter.succeeded(), "it ends a pause");
        assert!(!limiter.succeeded(), "there is none");
        for (admission, gap) in [
            (Admission::Admitted, false),
            (Admission::Repeated, false),
            (Admission::Paused, true),
            (Admission::Full, true),
        ] {
            assert_eq!(admission.is_gap(), gap, "{admission:?}");
        }
    }

    #[test]
    fn a_failure_by_the_real_clock_starts_a_pause() {
        let limiter = KeyedLimiter::new(MINUTE, 2);
        assert_eq!(limiter.ask("k"), Admission::Admitted);
        assert_eq!(limiter.ask("k"), Admission::Repeated);
        limiter.failed(&"k");
        assert_eq!(limiter.ask("k"), Admission::Paused);
        assert!(limiter.admit_at("k", Instant::now() + FIRST_PAUSE));
    }

    /// #395: what was held back is said when the interval is over or at once, and only once.
    #[test]
    fn what_was_held_back_is_flushed() {
        let sampler = LogSampler::new(INTERVAL);
        let start = Instant::now();
        assert_eq!(sampler.flush_at(true, start), None);
        assert_eq!(sampler.admit_at(start), Some(0));
        assert_eq!(sampler.flush_at(true, start), None, "nothing was held back");
        assert_eq!(sampler.admit_at(start), None);
        assert_eq!(sampler.admit_at(start), None);
        assert_eq!(sampler.flush_at(false, just_before(start + INTERVAL)), None);
        assert_eq!(sampler.flush_at(false, start + INTERVAL), Some(2));
        assert_eq!(sampler.flush_at(true, start + INTERVAL), None);
        // It was a line: the next one waits an interval, or for a reason not to.
        assert_eq!(sampler.admit_at(start + INTERVAL), None);
        assert_eq!(sampler.flush_at(false, start + INTERVAL), None);
        assert_eq!(sampler.flush_at(true, start + INTERVAL), Some(1));
        assert_eq!(sampler.admit_at(start + INTERVAL * 2), Some(0));
        assert_eq!(sampler.admit_at(start + INTERVAL * 2), None);
        assert_eq!(sampler.flush(true), Some(1));
        assert_eq!(sampler.flush(true), None);
    }

    #[test]
    fn the_real_clock_admits_the_first_event() {
        let limiter = KeyedLimiter::new(INTERVAL, 1);
        assert!(limiter.admit("k"));
        assert!(!limiter.admit("k"));
    }
}
