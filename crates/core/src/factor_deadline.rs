//! How long an account may lack the second factor that the instance asks of it (#566, ADR 0080): the count, without a
//! database.
//!
//! - **Time counts only while the app runs.** It is measured with a [`GraceClock`](crate::site_state::GraceClock), which no single
//!   wrong reading moves by more than an hour. While the app does not run nobody can set a factor up, and nobody who knows only the
//!   password can do it for them, so that time is worth nothing to either. A clock that is years ahead or behind, or that is put
//!   right after the start, therefore locks nobody.
//! - **Time is used up once.** A factor, a setting that asks nothing and another role stop the count, and it goes on with the
//!   rest when the account lacks a factor again. Only an account that lacked nothing for as long as the whole time gets it anew.
//! - **A longer time counts for everybody who is not over it yet, a shorter one only for a count that begins later**: nobody gets less
//!   than what they were told.
//! - **What is used up stays used up** until somebody releases the account, which forgets the count, or the account lacks nothing for long.

use crate::api_token::DAY_MS;
use crate::site_state::MAX_GRACE_STEP_MS;

/// The latest that an account is reminded: with so much time left (7 days), or with half of the whole time when that is less.
pub const REMINDER_MS: i64 = 7 * DAY_MS;

/// Whether the count of an account goes on. Each has what the clock showed when that began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counting {
    /// The account lacks the factor it needs.
    Since(i64),
    /// It lacks nothing, or nobody can log in to it.
    StoppedSince(i64),
}

/// The count of one account, in milliseconds of the clock that runs with the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactorTime {
    /// How much time the account has.
    pub length: i64,
    /// How much of it was used up when the count last began or stopped.
    pub used: i64,
    /// Whether the count goes on.
    pub counting: Counting,
}

impl FactorTime {
    /// A new count, with nothing used up.
    #[must_use]
    pub const fn begin(length: i64, shows: i64) -> Self {
        Self {
            length,
            used: 0,
            counting: Counting::Since(shows),
        }
    }

    /// How much is left when the clock shows `shows`; 0: the time is over.
    #[must_use]
    pub fn left(&self, shows: i64) -> i64 {
        let running = match self.counting {
            Counting::Since(from) => shows.saturating_sub(from).max(0),
            Counting::StoppedSince(_) => 0,
        };
        self.length
            .saturating_sub(self.used)
            .saturating_sub(running)
            .max(0)
    }

    /// Whether the time is over.
    #[must_use]
    pub fn is_over(&self, shows: i64) -> bool {
        self.left(shows) == 0
    }

    /// Whether the account is to be reminded: the count goes on, and not much is left.
    #[must_use]
    pub fn reminds(&self, shows: i64) -> bool {
        let left = self.left(shows);
        matches!(self.counting, Counting::Since(_))
            && left > 0
            && left <= REMINDER_MS.min(self.length / 2)
    }

    /// The count at a look at the accounts. `before`: what was known; `lacks`: whether the count has to go on; `length`: how much time
    /// the settings give now; `was` and `shows`: the clock at the look before and now. `None`: there is nothing to know any more.
    #[must_use]
    pub fn look(
        before: Option<Self>,
        lacks: bool,
        length: i64,
        was: i64,
        shows: i64,
    ) -> Option<Self> {
        let anew = lacks.then_some(Self::begin(length, shows));
        let Some(mut time) = before else {
            return anew;
        };
        // By the clock of before: a longer time that was set while the app did not run still counts.
        if !time.is_over(was) {
            time.length = time.length.max(length);
        }
        match time.counting {
            Counting::Since(_) if !lacks => Some(Self {
                used: time.length.saturating_sub(time.left(shows)),
                counting: Counting::StoppedSince(shows),
                ..time
            }),
            Counting::StoppedSince(from) if shows.saturating_sub(from) >= time.length => anew,
            Counting::StoppedSince(_) if lacks => Some(Self {
                counting: Counting::Since(shows),
                ..time
            }),
            _goes_on => Some(time),
        }
    }
}

/// The time of day at which `left` is used up if the app goes on running. `read_at`: when the clock was read last. While the app
/// runs that is a moment ago, and the answer stays the same from one look to the next; otherwise the time counts from `now`.
#[must_use]
pub fn until(left: i64, read_at: Option<i64>, now: i64) -> i64 {
    read_at
        .filter(|at| (0..=MAX_GRACE_STEP_MS).contains(&now.saturating_sub(*at)))
        .unwrap_or(now)
        .saturating_add(left)
}

#[cfg(test)]
#[path = "factor_deadline_tests.rs"]
mod tests;
