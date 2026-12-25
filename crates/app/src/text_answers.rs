//! What answers with a text may take of the server (#51, ADR 0067): how many there are at once, how slowly a client may take one, and
//! how much of the time one account may hold one.
//!
//! An answer is in memory until its client has all of it. So there are only a few places, and a count of requests would not share them:
//! a few accounts that take their answers as slowly as they may would hold all places the whole time. What counts is therefore **how long an
//! account held a place**. It has some of that time in reserve and gets it back slower than it passes.
//!
//! A large text takes more than one place ([`crate::text_shares`]), and its time counts that many times.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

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
    /// How long an account may hold a place after a quiet time. Whoever has held one for longer gets no other for a while.
    /// So many times as long where a text can take so many places.
    pub reserve: Duration,
    /// After how many seconds it has one of them back.
    pub regain: u32,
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
            reserve: Duration::from_secs(30),
            regain: 5,
            least: Duration::from_millis(250),
        }
    }
}

/// How long an account held places, each counted for itself, as it was at a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    at: Instant,
    time: Duration,
}

impl Held {
    /// What of it still counts at `now`.
    fn left(&self, regain: u32, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(self.at);
        self.time
            .saturating_sub(passed.checked_div(regain).unwrap_or_default())
    }
}

/// The answers of this process.
#[derive(Debug, Default)]
pub(crate) struct TextAnswers {
    pub(crate) limits: AnswerLimits,
    places: Arc<Places>,
    waiting: Arc<Places>,
    held: Arc<Mutex<BTreeMap<i64, Held>>>,
}

impl TextAnswers {
    pub(crate) fn new(limits: AnswerLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    /// How long the account has to wait before it may have a place again.
    fn pause(&self, user_id: i64, room: Room, now: Instant) -> Duration {
        let reserve = self.limits.reserve.saturating_mul(room.largest().times());
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.get(&user_id).map_or(Duration::ZERO, |held| {
            held.left(self.limits.regain, now)
                .saturating_sub(reserve)
                .saturating_mul(self.limits.regain)
        })
    }

    /// A place for an answer that takes `shares` of `room`. Whoever sends it keeps it to the end. While all are taken it waits for a moment.
    ///
    /// # Errors
    ///
    /// 429 when no place got free, when enough requests of the account wait already, or when it has held one for too long.
    pub(crate) async fn begin(
        &self,
        user_id: i64,
        room: Room,
        shares: Shares,
    ) -> Result<AnswerPlace, Problem> {
        let began = Instant::now();
        let mut waits = None;
        loop {
            // Each time: another answer of this account may have ended meanwhile.
            let pause = self.pause(user_id, room, Instant::now());
            if !pause.is_zero() {
                return Err(Problem::text_answer_rate(
                    i64::try_from(pause.as_millis()).unwrap_or(i64::MAX),
                ));
            }
            // As many for one account as this one takes, so it has no other.
            let taken = self.places.take_shares(
                (user_id, shares),
                (room.answers(self.limits.total), shares.count()),
                "answers with a text",
            );
            match taken {
                Ok(place) => {
                    return Ok(AnswerPlace {
                        _place: place,
                        user_id,
                        shares,
                        since: Instant::now(),
                        limits: self.limits,
                        held: Arc::clone(&self.held),
                    });
                }
                Err(problem) if began.elapsed() >= self.limits.wait => return Err(problem),
                Err(problem) => {
                    if waits.is_none() {
                        let most = (usize::MAX, self.limits.waiting);
                        let place = self.waiting.take(user_id, most, "waiting requests");
                        waits = Some(place.map_err(|_enough| problem)?);
                    }
                    tokio::time::sleep(BETWEEN_LOOKS).await;
                }
            }
        }
    }

    /// Forgets the accounts whose time does not count any more at `now`.
    pub(crate) fn sweep(&self, now: Instant) {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_id, held| !held.left(self.limits.regain, now).is_zero());
    }
}

/// See [`TextAnswers::begin`].
#[derive(Debug)]
pub(crate) struct AnswerPlace {
    _place: Place,
    user_id: i64,
    shares: Shares,
    since: Instant,
    limits: AnswerLimits,
    held: Arc<Mutex<BTreeMap<i64, Held>>>,
}

impl AnswerPlace {
    /// Counts the time until `now`.
    fn count(&self, now: Instant) {
        let own = now
            .saturating_duration_since(self.since)
            .max(self.limits.least)
            .saturating_mul(self.shares.times());
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let before = held
            .get(&self.user_id)
            .map_or(Duration::ZERO, |held| held.left(self.limits.regain, now));
        let _before = held.insert(
            self.user_id,
            Held {
                at: now,
                time: before.saturating_add(own),
            },
        );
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
