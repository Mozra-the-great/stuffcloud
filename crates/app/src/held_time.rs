//! For how much of the time one account may hold the places that texts share (#51, ADR 0067).
//!
//! A count of requests does not share a few places: a few accounts that are as slow as they may be would hold all of them the whole time. What counts
//! is therefore **how long an account held one**. It has some of that time in reserve and gets it back slower than it passes. Whoever has used
//! more has to pause, but never for longer than [`HeldTime::new`] says: an honest client on a slow line looks the same.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Whose places and time count together. Whoever comes with an edit link (ADR 0069) has no account, so what the links of all texts of an account
/// take is counted for itself: they do not hold up the account, and many texts with a link get no more than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Holder {
    /// An account.
    Account(i64),
    /// The edit links of the texts of this account.
    Links(i64),
    /// Somebody without an account, by the network line ([`crate::strangers`]).
    Stranger(i64),
    /// All of them together.
    Strangers,
}

impl Holder {
    /// Whose places count for a text. All clients without an account have those of one account together: how many network lines somebody has must not
    /// decide how much is left for the accounts. How long each line held them is counted for itself.
    pub(crate) const fn pooled(self) -> Self {
        match self {
            Self::Stranger(_) => Self::Strangers,
            Self::Account(_) | Self::Links(_) | Self::Strangers => self,
        }
    }
}

impl From<i64> for Holder {
    fn from(user_id: i64) -> Self {
        Self::Account(user_id)
    }
}

/// As the answers call it.
impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Account(_) => "this account",
            Self::Links(_) => "the edit links of the same owner",
            Self::Stranger(_) => "your network connection",
            Self::Strangers => "clients without an account",
        })
    }
}

/// How long an account held places, each counted for itself, as it was at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    at: Instant,
    time: Duration,
    /// What of it was free when it was counted.
    reserve: Duration,
}

/// The time that the accounts held places of one kind.
#[derive(Debug)]
pub(crate) struct HeldTime {
    /// After how many seconds an account has one of them back.
    regain: u32,
    longest_pause: Duration,
    accounts: Mutex<BTreeMap<Holder, Held>>,
}

impl HeldTime {
    /// An account has a second back after `regain` seconds, and no pause is longer than `longest_pause`.
    pub(crate) const fn new(regain: u32, longest_pause: Duration) -> Self {
        Self {
            regain,
            longest_pause,
            accounts: Mutex::new(BTreeMap::new()),
        }
    }

    fn accounts(&self) -> MutexGuard<'_, BTreeMap<Holder, Held>> {
        // Plain numbers; a panic elsewhere cannot leave them half written.
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What of it still counts at `now`.
    fn left(&self, held: &Held, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(held.at);
        held.time
            .saturating_sub(passed.checked_div(self.regain).unwrap_or_default())
    }

    /// How long the account has to wait at `now` before it may have a place again.
    pub(crate) fn pause(&self, holder: impl Into<Holder>, now: Instant) -> Duration {
        self.accounts()
            .get(&holder.into())
            .map_or(Duration::ZERO, |held| {
                self.left(held, now)
                    .saturating_sub(held.reserve)
                    .saturating_mul(self.regain)
            })
    }

    /// Counts that the account held a place for `time` until `now`, where `reserve` is free.
    pub(crate) fn count(
        &self,
        holder: impl Into<Holder>,
        time: Duration,
        reserve: Duration,
        now: Instant,
    ) {
        let holder = holder.into();
        let most = reserve.saturating_add(
            self.longest_pause
                .checked_div(self.regain)
                .unwrap_or_default(),
        );
        let mut accounts = self.accounts();
        let before = accounts
            .get(&holder)
            .map_or(Duration::ZERO, |held| self.left(held, now));
        let _before = accounts.insert(
            holder,
            Held {
                at: now,
                time: before.saturating_add(time).min(most),
                reserve,
            },
        );
    }

    /// Forgets the accounts whose time does not count any more at `now`.
    pub(crate) fn sweep(&self, now: Instant) {
        self.accounts()
            .retain(|_id, held| !self.left(held, now).is_zero());
    }

    /// How much counts for the account at `now`.
    #[cfg(test)]
    pub(crate) fn counted(&self, user_id: i64, now: Instant) -> Option<Duration> {
        self.accounts()
            .get(&user_id.into())
            .map(|held| self.left(held, now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const RESERVE: Duration = Duration::from_secs(30);

    fn table() -> HeldTime {
        HeldTime::new(5, Duration::from_mins(5))
    }

    /// The links of an account and the account do not hold each other up.
    #[test]
    fn the_links_of_an_account_count_for_themselves() {
        let (held, now) = (table(), Instant::now());
        held.count(Holder::Links(1), Duration::MAX, RESERVE, now);
        assert_eq!(held.pause(Holder::Links(1), now), 300 * SECOND);
        assert_eq!(held.pause(1, now), Duration::ZERO);
        assert_eq!(held.pause(Holder::Links(2), now), Duration::ZERO);
        assert_eq!(Holder::from(1).to_string(), "this account");
        assert_eq!(
            Holder::Links(1).to_string(),
            "the edit links of the same owner"
        );
    }

    #[test]
    fn whoever_held_a_place_for_long_has_to_pause() {
        let (held, now) = (table(), Instant::now());
        assert_eq!(held.pause(1, now), Duration::ZERO);
        held.count(1, 30 * SECOND, RESERVE, now);
        // The reserve is used up, and nothing more.
        assert_eq!(held.pause(1, now), Duration::ZERO);
        // One place may go beyond it, and is paid back.
        held.count(1, 40 * SECOND, RESERVE, now);
        assert_eq!(held.pause(1, now), 200 * SECOND);
        assert_eq!(held.pause(1, now + 199 * SECOND), SECOND);
        assert_eq!(held.pause(1, now + 200 * SECOND), Duration::ZERO);
        assert_eq!(held.pause(2, now), Duration::ZERO, "somebody else");
        // It is forgotten when nothing of it counts any more.
        held.sweep(now + 349 * SECOND);
        assert_eq!(held.accounts().len(), 1);
        held.sweep(now + 350 * SECOND);
        assert_eq!(held.accounts().len(), 0);
    }

    /// The finding: whoever read 20 MB on a slow line had to pause for 37 minutes.
    #[test]
    fn no_pause_is_longer_than_the_longest() {
        let (held, now) = (table(), Instant::now());
        held.count(1, 89 * SECOND, RESERVE, now);
        assert_eq!(held.pause(1, now), 295 * SECOND);
        held.count(1, 2 * SECOND, RESERVE, now);
        assert_eq!(held.pause(1, now), 300 * SECOND);
        held.count(1, Duration::MAX, RESERVE, now);
        assert_eq!(held.pause(1, now), 300 * SECOND);
        assert_eq!(held.pause(1, now + 300 * SECOND), Duration::ZERO);
        // Also when less is free the next time.
        held.count(2, Duration::MAX, 5 * RESERVE, now);
        assert_eq!(held.pause(2, now), 300 * SECOND);
        held.count(2, SECOND, RESERVE, now + 300 * SECOND);
        assert_eq!(held.pause(2, now + 300 * SECOND), 300 * SECOND);
    }

    /// The finding: four accounts that hold a place whenever they get one kept everybody else out for two minutes. Their share is a fifth of
    /// the time after the reserve, so of four places less than one is taken by them.
    #[test]
    fn a_few_accounts_do_not_keep_the_places() {
        let (held, start) = (table(), Instant::now());
        let longest = 10 * SECOND;
        let mut taken = Duration::ZERO;
        for user_id in 1..=4 {
            let mut now = start;
            while now < start + 600 * SECOND {
                let pause = held.pause(user_id, now);
                if pause.is_zero() {
                    now += longest;
                    held.count(user_id, longest, RESERVE, now);
                    taken += longest;
                } else {
                    now += pause;
                }
            }
        }
        let all = 4 * 600 * SECOND;
        assert!(taken < all.mul_f64(0.3), "{taken:?} of {all:?}");
        assert!(taken > all.mul_f64(0.2), "{taken:?} of {all:?}");
    }
}
