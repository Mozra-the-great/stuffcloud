//! How long a site stays online whose owner may no longer host it where it is (#525, ADR 0078): the count of the seven
//! days, without a database.
//!
//! - **The end is a time of day.** It holds however long the app did not run: a period that ended meanwhile is over at the
//!   next look.
//! - **A second clock bounds a start that was written with a wrong one.** It counts only while the app runs
//!   ([`GraceClock`](crate::site_state::GraceClock)). When it has counted the whole time and [`CLOCK_SLACK_MS`] more, the period is
//!   over whatever the time of day says. So a start that lies in the future keeps no site online for years.
//! - **Time is used up once.** A right that comes back stops the count, and one that is lost again goes on with what is left
//!   ([`HostingPeriod::used`]). Only an owner who had the right for as long as the whole period gets a new one.
//! - **What is over stays over**, with one exception: the clock shows a time before the end that is possible. Then the one that said
//!   "over" was ahead. Possible is what lies neither before the last look before the end nor before what the running clock has
//!   counted; the earlier of the two decides, because a look can have been wrong as well. After days without the app a clock that is behind
//!   can pass for a right one, until the running clock ends the period for good.
//! - **A return is corrected later** when its time turns out to lie in the future: then only what the running clock had counted
//!   was used up ([`Right::Back::seen`]).

use serde::Serialize;

use crate::api_token::DAY_MS;

/// How long a site stays online after its owner lost the right to host it: 7 days. The table `hosting_periods` has the same number.
pub const STAYS_ONLINE_MS: i64 = 7 * DAY_MS;

/// How much more than that the clock of the running app has to count before it ends a period by itself: a day. Every wrong
/// reading can move that clock by an hour, so it must not be the first to say that the time is over.
pub const CLOCK_SLACK_MS: i64 = DAY_MS;

/// How far in the future a return can lie without being taken for one under a wrong clock: a minute. A write that comes while a pass waits
/// for the database is a moment later than the pass, and a clock is put right in small steps.
pub const CLOCK_STEP_MS: i64 = 60_000;

/// What took the right away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum LossCause {
    /// The zone lets others host now.
    Zone,
    /// The account has another role.
    Role,
    /// The app found it so: from before it counted this, or changed outside of it.
    Unknown,
}

impl LossCause {
    /// All of them.
    pub const ALL: [Self; 3] = [Self::Zone, Self::Role, Self::Unknown];

    /// The stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zone => "zone",
            Self::Role => "role",
            Self::Unknown => "unknown",
        }
    }

    /// The cause with this stored name; any other text is [`LossCause::Unknown`].
    #[must_use]
    pub fn from_stored(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|cause| cause.as_str() == text)
            .unwrap_or(Self::Unknown)
    }
}

/// A look at both clocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// The time of day (UTC milliseconds since 1970).
    pub now: i64,
    /// What the clock shows that counts only while the app runs.
    pub shows: i64,
}

/// Whether the owner has the right at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Right {
    /// No: the count runs, or is over.
    Lost {
        /// Since when.
        since: i64,
        /// What the running clock showed then.
        from: i64,
        /// The site is offline. The time is the earliest that can be right, by the last look at which it was not over yet and by the
        /// running clock; only a clock that shows a time from there up to the end brings the site back.
        over_after: Option<i64>,
    },
    /// Yes, again.
    Back {
        /// Since when.
        at: i64,
        /// What [`HostingPeriod::used`] is if the clock was ahead at that moment: what the running clock had counted.
        seen: i64,
    },
}

/// The count of one site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostingPeriod {
    /// How much of [`STAYS_ONLINE_MS`] was used up before the right was lost this time, or until it came back.
    pub used: i64,
    /// How it stands.
    pub right: Right,
}

impl HostingPeriod {
    /// Whether a right that is lost at `now` goes on with the count of before: its owner had it for less than a whole period.
    #[must_use]
    pub const fn goes_on(&self, now: i64) -> bool {
        match self.right {
            Right::Lost { .. } => true,
            Right::Back { at, .. } => now.saturating_sub(at) < STAYS_ONLINE_MS,
        }
    }

    /// The right is lost. `before`: what is known of the last time. One that is lost already stays as it is.
    #[must_use]
    pub fn lose(before: Option<Self>, at: Reading) -> Self {
        let used = match before {
            Some(lost) if matches!(lost.right, Right::Lost { .. }) => return lost,
            Some(period) if period.goes_on(at.now) => period.look(at, None).used,
            _ => 0,
        };
        Self {
            used,
            right: Right::Lost {
                since: at.now,
                from: at.shows,
                over_after: None,
            },
        }
        .look(at, None)
    }

    /// The right is back.
    #[must_use]
    pub fn give_back(self, at: Reading) -> Self {
        let Right::Lost {
            since,
            from,
            over_after,
        } = self.right
        else {
            return self;
        };
        let passed = if over_after.is_some() {
            STAYS_ONLINE_MS
        } else {
            at.now
                .saturating_sub(since)
                .max(counted(from, at.shows))
                .clamp(0, STAYS_ONLINE_MS)
        };
        let used = self.used.saturating_add(passed).min(STAYS_ONLINE_MS);
        let seen = self.used.saturating_add(ran(from, at.shows)).min(used);
        Self {
            used,
            right: Right::Back { at: at.now, seen },
        }
    }

    /// From when on the site is offline; `None`: the owner has the right.
    #[must_use]
    pub const fn until(&self) -> Option<i64> {
        match self.right {
            Right::Lost { since, .. } => Some(since.saturating_add(self.rest())),
            Right::Back { .. } => None,
        }
    }

    /// Whether the site is offline for this.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        matches!(
            self.right,
            Right::Lost {
                over_after: Some(_),
                ..
            }
        )
    }

    /// How it stands at `at`. `last`: the time of day at the look before this one.
    #[must_use]
    pub fn look(self, at: Reading, last: Option<i64>) -> Self {
        if let Right::Back { at: back, seen } = self.right
            && back > at.now.saturating_add(CLOCK_STEP_MS)
        {
            // Nobody gets the right in the future: the clock was ahead then, or is behind now.
            return Self {
                used: seen,
                right: Right::Back { at: at.now, seen },
            };
        }
        let (
            Right::Lost {
                since,
                from,
                over_after,
            },
            Some(until),
        ) = (self.right, self.until())
        else {
            return self;
        };
        let counted_out = counted(from, at.shows) >= self.rest();
        let over_after = match over_after {
            // The clock of before was ahead.
            Some(after) if !counted_out && after <= at.now && at.now < until => None,
            Some(after) => Some(after),
            // Nothing that the time of day says later brings this one back.
            None if counted_out => Some(until),
            None if at.now >= until => {
                let possible = since.saturating_add(ran(from, at.shows)).min(until);
                Some(last.map_or(since, |last| last.max(since)).min(possible))
            }
            None => None,
        };
        Self {
            right: Right::Lost {
                since,
                from,
                over_after,
            },
            ..self
        }
    }

    /// How much of the time is left when the right is lost.
    const fn rest(&self) -> i64 {
        STAYS_ONLINE_MS.saturating_sub(self.used)
    }
}

/// How much time the running clock has counted since it showed `from`. Every wrong reading can add an hour to it.
const fn ran(from: i64, shows: i64) -> i64 {
    let ran = shows.saturating_sub(from);
    if ran.is_positive() { ran } else { 0 }
}

/// How much of that is sure.
const fn counted(from: i64, shows: i64) -> i64 {
    shows.saturating_sub(from).saturating_sub(CLOCK_SLACK_MS)
}

#[cfg(test)]
#[path = "hosting_period_tests.rs"]
mod tests;
