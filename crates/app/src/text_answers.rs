//! What answers with a text may take of the server (#51, ADR 0067): how many there are at once, how slowly a client may take one, and
//! how much of the time one account may hold one.
//!
//! An answer is in memory until its client has all of it. So there are only a few places, and what counts for an account is **how long it held
//! one** (`held_time`).
//!
//! A large text takes more than one place ([`crate::text_shares`]), and its time counts that many times.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::held_time::{HeldTime, Holder};
use crate::hosting::{Patience, Place, Places};
use crate::problem::Problem;
use crate::text_shares::{Room, Shares};

/// How often one who waits for a place looks again.
const BETWEEN_LOOKS: Duration = Duration::from_millis(50);

/// What answers with a text may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerLimits {
    /// How many are in memory at once, for an instance with texts of the usual size. With larger ones there is more room (ADR 0067), and one
    /// account has one answer in any case.
    pub total: usize,
    /// How slow a client may be.
    pub patience: Patience,
    /// How long a request waits for a place.
    pub wait: Duration,
    /// How many requests of one account wait at once. Each has a connection and what belongs to it.
    pub waiting: usize,
    /// How many requests with an edit link wait at once, those of all accounts together. They have places among those of strangers (ADR 0069,
    /// ADR 0070), and without this bound accounts that work together could take them all.
    pub waiting_links: usize,
    /// How long an account may hold a place after a quiet time. Whoever has held one for longer gets no other for a while.
    /// So many times as long where a text can take so many places.
    pub reserve: Duration,
    /// After how many seconds it has one of them back.
    pub regain: u32,
    /// How long it waits for the next one at most, however long it held them.
    pub longest_pause: Duration,
    /// What an answer counts at least.
    pub least: Duration,
}

impl Default for AnswerLimits {
    fn default() -> Self {
        Self {
            total: 4,
            // Tighter than those of a copy of an account: an answer is all in memory, and it is large.
            patience: Patience {
                stalled: Duration::from_secs(10),
                grace: Duration::from_secs(30),
                bytes_per_second: 128 * 1024,
            },
            wait: Duration::from_secs(5),
            waiting: 4,
            waiting_links: 32,
            reserve: Duration::from_secs(30),
            regain: 5,
            longest_pause: Duration::from_mins(5),
            least: Duration::from_millis(250),
        }
    }
}

/// The answers of this process.
#[derive(Debug)]
pub(crate) struct TextAnswers {
    pub(crate) limits: AnswerLimits,
    places: Arc<Places>,
    waiting: Arc<Places>,
    /// Those with an edit link, so that they never take the places of accounts.
    waiting_links: Arc<Places>,
    held: Arc<HeldTime>,
}

impl Default for TextAnswers {
    fn default() -> Self {
        Self::new(AnswerLimits::default())
    }
}

impl TextAnswers {
    pub(crate) fn new(limits: AnswerLimits) -> Self {
        Self {
            limits,
            places: Arc::default(),
            waiting: Arc::default(),
            waiting_links: Arc::default(),
            held: Arc::new(HeldTime::new(limits.regain, limits.longest_pause)),
        }
    }

    /// A place for an answer that takes `shares` of `room`. Whoever sends it keeps it to the end. While all are taken it waits for a moment.
    ///
    /// # Errors
    ///
    /// 429 when no place got free, when enough requests of the account or enough with an edit link wait already, or when it has held one for too long.
    pub(crate) async fn begin(
        &self,
        holder: impl Into<Holder>,
        room: Room,
        shares: Shares,
    ) -> Result<AnswerPlace, Problem> {
        let holder = holder.into();
        let began = Instant::now();
        let mut waits = None;
        loop {
            // Each time: another answer of this account may have ended meanwhile.
            let pause = self.held.pause(holder, Instant::now());
            if !pause.is_zero() {
                return Err(Problem::text_answer_rate(
                    holder,
                    i64::try_from(pause.as_millis()).unwrap_or(i64::MAX),
                ));
            }
            // As many for one account as this one takes, so it has no other.
            let taken = self.places.take_shares(
                (holder, shares),
                (room.answers(self.limits.total), shares.count()),
                "answers with a text",
            );
            match taken {
                Ok(place) => {
                    return Ok(AnswerPlace {
                        _place: place,
                        holder,
                        shares,
                        since: Instant::now(),
                        least: self.limits.least,
                        reserve: self.limits.reserve.saturating_mul(room.largest().times()),
                        held: Arc::clone(&self.held),
                    });
                }
                Err(problem) if began.elapsed() >= self.limits.wait => return Err(problem),
                Err(problem) => {
                    if waits.is_none() {
                        let own = self.limits.waiting;
                        let (line, all) = match holder {
                            Holder::Account(_) => (&self.waiting, usize::MAX),
                            // No answer with a text goes to the last two.
                            Holder::Links(_) | Holder::Stranger(_) | Holder::Strangers => {
                                (&self.waiting_links, self.limits.waiting_links)
                            }
                        };
                        let place = line.take(holder, (all, own), "waiting requests");
                        waits = Some(place.map_err(|_enough| problem)?);
                    }
                    tokio::time::sleep(BETWEEN_LOOKS).await;
                }
            }
        }
    }

    /// Forgets the accounts whose time does not count any more at `now`.
    pub(crate) fn sweep(&self, now: Instant) {
        self.held.sweep(now);
    }
}

/// See [`TextAnswers::begin`].
#[derive(Debug)]
pub(crate) struct AnswerPlace {
    _place: Place,
    holder: Holder,
    shares: Shares,
    since: Instant,
    least: Duration,
    /// What the instance leaves free, as it was at the beginning.
    reserve: Duration,
    held: Arc<HeldTime>,
}

impl AnswerPlace {
    /// Counts the time until `now`.
    fn count(&self, now: Instant) {
        let own = now
            .saturating_duration_since(self.since)
            .max(self.least)
            .saturating_mul(self.shares.times());
        self.held.count(self.holder, own, self.reserve, now);
    }
}

impl Drop for AnswerPlace {
    // Before the place itself is free, which is dropped after this.
    fn drop(&mut self) {
        self.count(Instant::now());
    }
}

#[cfg(test)]
#[path = "text_answers_tests.rs"]
mod tests;
