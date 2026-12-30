//! How often somebody may try the password of a site, and how many passwords are checked at once.
//!
//! Everything is in memory and gone with the process. A client is known by numbers only: hashes of its address and the
//! site under a random key of the process, so neither an address nor a name is kept.
//!
//! - **A client** (an IPv4 address, or a /64 of IPv6) has five wrong passwords for each site. After that it waits, one second
//!   first and twice as long each time, ten minutes at most. It is slowed down, never locked out.
//! - **A line** ([`line_of`]: an IPv4 address, or a /56 of IPv6, which has 256 clients in it) has twenty for each site, with the same waits but a minute at most, because
//!   strangers can share a /56, and one attempt a second over all sites, 30 at once after a quiet time. This one counts right passwords too: somebody with a
//!   hundred sites of their own could keep all places busy with them.
//! - **A network** ([`network_of`]: a /24 of IPv4, or a /48 of IPv6, which has 256 lines in it) has a quarter of what a site takes: one
//!   attempt in two seconds, 15 at once after a quiet time. Over all sites it has five a second, 60 at once.
//! - **A site** takes two attempts a second from everybody together, and 30 at once after a quiet time. **Half of that is a reserve** for
//!   networks with fewer than three wrong passwords there, so whoever floods a site from a few networks uses up the other half only.
//!   Each network can take three attempts of the reserve in six hours, so it takes thousands to keep others waiting; whoever is in already notices nothing.
//! - **The process** checks a few passwords at once, because each takes the memory and time of a hash. A site has one of these
//!   places at most, and its other attempts wait for that one. Each side has places of its own, so nobody from the internet can keep the LAN waiting.
//!
//! A client without a known address has no rules of its own, because they would hold for everybody together: then a few wrong
//! passwords of one visitor would keep all others out. The pace of the site stays.

use std::collections::HashMap;
use std::hash::{BuildHasher as _, RandomState};
use std::net::IpAddr;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use argon2::password_hash::Error as HashError;
use argon2::{Argon2, PasswordHash, PasswordVerifier as _};
use stuffcloud_core::account::normalize_password;
use stuffcloud_core::client_ip::{Bucket, line_of, network_of};
use stuffcloud_core::throttle::{Failures, Pace, Rule};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// How long the wrong passwords of a client and of a line count after the last one. It decides how much guessing is possible: whoever pauses for
/// that long starts anew (ADR 0073; a test has the numbers for a day).
const FORGOTTEN_AFTER_MS: i64 = 900_000;

/// Wrong passwords of one client for one site.
pub const CLIENT_RULE: Rule = Rule {
    free: 5,
    base_ms: 1_000,
    max_ms: 600_000,
    window_ms: FORGOTTEN_AFTER_MS,
};

/// Wrong passwords of one line for one site. Its longest wait is not that of a client: some providers give each customer a /64 only, so
/// strangers share a /56 and would keep each other out for ten minutes.
pub const LINE_RULE: Rule = Rule {
    free: 20,
    base_ms: 1_000,
    max_ms: 60_000,
    window_ms: FORGOTTEN_AFTER_MS,
};

/// Attempts of one line for all sites, right ones included.
pub const LINE_PACE: Pace = Pace {
    interval_ms: 1_000,
    burst: 30,
    overdraft: 0,
};

/// Wrong passwords of one network for one site. Beyond the free ones it does not wait, but it gets nothing of the reserve of the site
/// any more, for six hours after the last one. A visitor who mistypes once or twice still does. It is that long because an attacker gets
/// these three with each network again and again: to use up the reserve all the time takes 7,200 networks, and with a quarter of an hour it
/// would take 300.
pub const NETWORK_RULE: Rule = Rule {
    free: 3,
    base_ms: 1_000,
    max_ms: 60_000,
    window_ms: 21_600_000,
};

/// Attempts of one network for one site, right ones included: a quarter of what the site takes.
pub const NETWORK_PACE: Pace = Pace {
    interval_ms: 2_000,
    burst: 15,
    overdraft: 0,
};

/// Attempts of one network for all sites. Otherwise one with many lines and many sites could fill the places for the checks.
pub const NETWORK_TOTAL_PACE: Pace = Pace {
    interval_ms: 200,
    burst: 60,
    overdraft: 0,
};

/// Attempts for one site: this much from everybody, and as much again from the reserve.
pub const SITE_PACE: Pace = Pace {
    interval_ms: 1_000,
    burst: 15,
    overdraft: 0,
};

/// The most entries of each kind that are remembered. Beyond that the one that was quiet longest is forgotten.
pub const CAPACITY: usize = 10_000;

/// Checks that wait for a place, for each place.
const QUEUE_PER_PLACE: usize = 8;

/// Attempts for one site at once: one that is checked or waits for a place, the others wait for it.
const PER_SITE: usize = 8;

/// The longest that a check waits for its place.
pub const MAX_WAIT: Duration = Duration::from_secs(3);

/// Whose attempt it is, as numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    /// The client, the line and the network at this site, and the last two alone.
    client: Option<Client>,
    site: u64,
    number: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Client {
    here: u64,
    line_here: u64,
    network_here: u64,
    line: u64,
    network: u64,
}

/// So many attempts are remembered with their times: as many as can be undecided at a site, and the last one before them.
const KEPT: usize = PER_SITE + 1;

/// Which attempt it is. Its time does not tell: two can have the same, and [`Wrong::keep`] changes it.
type Number = NonZeroU64;

/// Wrong passwords, and attempts that nobody has decided yet.
#[derive(Debug, Clone, Copy, Default)]
struct Wrong {
    count: u32,
    /// The last ones with the time when they began, the latest first. Not empty as long as something is counted.
    last: [Option<(Number, i64)>; KEPT],
}

impl Wrong {
    fn failures(&self) -> Failures {
        Failures {
            count: self.count,
            last_at: self
                .last
                .iter()
                .flatten()
                .next()
                .map_or(0, |(_number, time)| *time),
        }
    }

    /// Keeps what still counts at `now`; `false`: nothing does.
    fn keep(&mut self, rule: Rule, now: i64) -> bool {
        let current = rule.current(self.failures(), now);
        // A clock that was set back, or a request that took longer to arrive than the one before.
        for (_number, time) in self.last.iter_mut().flatten() {
            *time = (*time).min(now);
        }
        current.count > 0
    }

    fn add(&mut self, number: Number, now: i64) {
        self.count = self.count.saturating_add(1);
        // Up to the first free place, or over the oldest one.
        let free = self.last.iter().take_while(|one| one.is_some()).count();
        let mut moved = Some((number, now));
        for one in self.last.iter_mut().take(free.saturating_add(1)) {
            moved = std::mem::replace(one, moved);
        }
    }

    /// Attempt `number` was no wrong one. The wait begins at the one before it again, and not at another one that was decided meanwhile.
    fn take_back(&mut self, number: Number) {
        let known = self.last.iter().flatten().count();
        let is_it =
            |one: &&mut Option<(Number, i64)>| one.is_some_and(|(other, _)| other == number);
        // One that is not known any more stays counted.
        let Some(found) = self.last.iter_mut().find(is_it) else {
            return;
        };
        self.count = self.count.saturating_sub(1);
        // Without any time those that are left would be forgotten at once.
        if self.count == 0 || known > 1 {
            *found = None;
        }
    }
}

#[derive(Debug, Default)]
struct Tables {
    /// How many attempts there were.
    attempts: u64,
    /// Wrong passwords of clients, of lines and of networks, for each site.
    clients: HashMap<u64, Wrong>,
    lines_here: HashMap<u64, Wrong>,
    networks_here: HashMap<u64, Wrong>,
    /// The paces of lines, of networks (at one site and over all), and of sites with their reserves.
    lines: HashMap<u64, i64>,
    network_paces: HashMap<u64, i64>,
    networks: HashMap<u64, i64>,
    sites: HashMap<u64, i64>,
    reserves: HashMap<u64, i64>,
}

impl Tables {
    /// The number of the next attempt. A `u64` does not run out.
    fn number(&mut self) -> Number {
        self.attempts = self.attempts.saturating_add(1);
        Number::new(self.attempts).unwrap_or(Number::MIN)
    }

    /// Forgets everybody who could start anew.
    fn forget(&mut self, now: i64) {
        forget_failures(&mut self.clients, CLIENT_RULE, now);
        forget_failures(&mut self.lines_here, LINE_RULE, now);
        forget_failures(&mut self.networks_here, NETWORK_RULE, now);
        forget_idle(&mut self.lines, LINE_PACE, now);
        forget_idle(&mut self.network_paces, NETWORK_PACE, now);
        forget_idle(&mut self.networks, NETWORK_TOTAL_PACE, now);
        forget_idle(&mut self.sites, SITE_PACE, now);
        forget_idle(&mut self.reserves, SITE_PACE, now);
    }

    /// Takes an attempt from what `site` has for everybody, or else from its reserve when `quiet`.
    fn admit(&mut self, site: u64, quiet: bool, now: i64, capacity: usize) -> Result<(), i64> {
        let (map, spent) = match SITE_PACE.admit(state(&self.sites, site), now) {
            Ok(spent) => (&mut self.sites, spent),
            Err(wait) if quiet => {
                let spent = SITE_PACE
                    .admit(state(&self.reserves, site), now)
                    .map_err(|other| other.min(wait))?;
                (&mut self.reserves, spent)
            }
            Err(wait) => return Err(wait),
        };
        remember(map, site, spent, capacity, |spent| *spent);
        Ok(())
    }
}

/// The attempts so far.
#[derive(Debug)]
pub struct Attempts {
    random: RandomState,
    tables: Mutex<Tables>,
    capacity: usize,
}

/// What is known of `key`; nothing at first.
pub(crate) fn state<V: Copy + Default>(map: &HashMap<u64, V>, key: u64) -> V {
    map.get(&key).copied().unwrap_or_default()
}

/// Forgets who has no failures left that count.
fn forget_failures(map: &mut HashMap<u64, Wrong>, rule: Rule, now: i64) {
    map.retain(|_, wrong| wrong.keep(rule, now));
}

/// What `key` has done so far; nothing at first.
fn failures(map: &HashMap<u64, Wrong>, key: u64) -> Failures {
    map.get(&key).map(Wrong::failures).unwrap_or_default()
}

/// Forgets who could start anew.
pub(crate) fn forget_idle(map: &mut HashMap<u64, i64>, pace: Pace, now: i64) {
    map.retain(|_, spent| {
        *spent = pace.current(*spent, now);
        !pace.is_idle(*spent, now)
    });
}

/// Takes attempt `number` back.
fn take_back(map: &mut HashMap<u64, Wrong>, key: u64, number: Number) {
    if let Some(wrong) = map.get_mut(&key) {
        wrong.take_back(number);
    }
}

/// Puts `value` into `map` and keeps it at `capacity` entries: the one with the smallest `age` goes.
pub(crate) fn remember<V>(
    map: &mut HashMap<u64, V>,
    key: u64,
    value: V,
    capacity: usize,
    age: impl Fn(&V) -> i64,
) {
    let _before = map.insert(key, value);
    if map.len() > capacity {
        let oldest = map
            .iter()
            .min_by_key(|(_, value)| age(value))
            .map(|(key, _)| *key);
        let _gone = oldest.and_then(|key| map.remove(&key));
    }
}

impl Attempts {
    /// Nobody has tried anything yet; at most `capacity` entries of each kind are remembered.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            random: RandomState::new(),
            tables: Mutex::default(),
            capacity,
        }
    }

    /// Admits an attempt for `host` at `now` (Unix milliseconds) and counts it as a wrong one until [`Attempts::undo`]
    /// or [`Attempts::succeeded`] says otherwise, so many at once gain nothing. `client` is `None` when nobody can say who it is.
    ///
    /// # Errors
    ///
    /// The time to wait in milliseconds. Then nothing was counted.
    pub fn begin(&self, client: Option<IpAddr>, host: &str, now: i64) -> Result<Attempt, i64> {
        let mut guard = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        // Its fields one by one, which a guard does not lend.
        let tables = &mut *guard;
        let attempt = Attempt {
            client: client.map(|address| Client {
                here: self.random.hash_one((Bucket::of(address), host)),
                line_here: self.random.hash_one((line_of(address), host)),
                network_here: self.random.hash_one((network_of(address), host)),
                line: self.random.hash_one(line_of(address)),
                network: self.random.hash_one(network_of(address)),
            }),
            site: self.random.hash_one(host),
            number: tables.number(),
        };
        tables.forget(now);
        let capacity = self.capacity;
        let Some(client) = attempt.client else {
            tables.admit(attempt.site, true, now, capacity)?;
            return Ok(attempt);
        };
        let network_failures = failures(&tables.networks_here, client.network_here);
        let waits = [
            CLIENT_RULE.wait(failures(&tables.clients, client.here), now),
            LINE_RULE.wait(failures(&tables.lines_here, client.line_here), now),
        ];
        if let Some(wait) = waits.into_iter().flatten().max() {
            return Err(wait);
        }
        let line = LINE_PACE.admit(state(&tables.lines, client.line), now)?;
        let network = NETWORK_TOTAL_PACE.admit(state(&tables.networks, client.network), now)?;
        let here = state(&tables.network_paces, client.network_here);
        let network_here = NETWORK_PACE.admit(here, now)?;
        // The last one that can refuse, so nothing is counted before it.
        let quiet = network_failures.count < NETWORK_RULE.free;
        tables.admit(attempt.site, quiet, now, capacity)?;
        for (map, key, spent) in [
            (&mut tables.lines, client.line, line),
            (&mut tables.networks, client.network, network),
            (&mut tables.network_paces, client.network_here, network_here),
        ] {
            remember(map, key, spent, capacity, |spent| *spent);
        }
        for (map, key) in [
            (&mut tables.clients, client.here),
            (&mut tables.lines_here, client.line_here),
            (&mut tables.networks_here, client.network_here),
        ] {
            let mut wrong = map.remove(&key).unwrap_or_default();
            wrong.add(attempt.number, now);
            remember(map, key, wrong, capacity, |wrong| wrong.failures().last_at);
        }
        Ok(attempt)
    }

    /// The password was right: the client starts anew, and the attempt was no wrong one of its line and network. The pace stays spent.
    pub fn succeeded(&self, attempt: Attempt) {
        self.undo(attempt);
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        let _gone = attempt
            .client
            .and_then(|client| tables.clients.remove(&client.here));
    }

    /// It was no wrong password, so whoever had waited long enough for it need not wait again.
    pub fn undo(&self, attempt: Attempt) {
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = attempt.client {
            take_back(&mut tables.clients, client.here, attempt.number);
            take_back(&mut tables.lines_here, client.line_here, attempt.number);
            take_back(
                &mut tables.networks_here,
                client.network_here,
                attempt.number,
            );
        }
    }
}

/// Why a password was not checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotChecked {
    /// Too many others are waiting.
    Busy,
    /// The stored hash cannot be used, or the check broke off. For the log.
    Broken(String),
}

/// Checks passwords, a few at once and one of each site.
#[derive(Debug)]
pub struct Checks {
    places: Arc<Semaphore>,
    queue: Semaphore,
    /// Whose turn it is at a site. Everybody who waits or is checked holds a part of the `Arc`.
    turns: Mutex<HashMap<u64, Arc<Semaphore>>>,
    max_wait: Duration,
}

/// Whether `password` is the one of the Argon2id hash `stored`, which brings its own parameters.
fn matches(password: &str, stored: &str) -> Result<bool, NotChecked> {
    let broken = |error: &dyn std::fmt::Display| NotChecked::Broken(error.to_string());
    let hash = PasswordHash::new(stored).map_err(|error| broken(&error))?;
    match Argon2::default().verify_password(normalize_password(password).as_bytes(), &hash) {
        Ok(()) => Ok(true),
        Err(HashError::PasswordInvalid) => Ok(false),
        Err(error) => Err(broken(&error)),
    }
}

impl Checks {
    /// `places` checks at once; up to eight times as many wait for a place. Each waits for at most `max_wait`.
    #[must_use]
    pub fn new(places: usize, max_wait: Duration) -> Self {
        Self {
            places: Arc::new(Semaphore::new(places)),
            queue: Semaphore::new(places.saturating_mul(QUEUE_PER_PLACE)),
            turns: Mutex::default(),
            max_wait,
        }
    }

    /// The turn at a site, unless enough wait for it already.
    fn turn(&self, site: u64) -> Result<Arc<Semaphore>, NotChecked> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        // The table holds one part itself.
        turns.retain(|_, turn| Arc::strong_count(turn) > 1);
        let turn = turns
            .entry(site)
            .or_insert_with(|| Arc::new(Semaphore::new(1)));
        if Arc::strong_count(turn) > PER_SITE {
            return Err(NotChecked::Busy);
        }
        Ok(Arc::clone(turn))
    }

    /// Waits for the turn at the site first and then for a place, so one site never fills the queue for the places.
    async fn place(&self, turn: Arc<Semaphore>) -> Result<[OwnedSemaphorePermit; 2], NotChecked> {
        let closed = |error: tokio::sync::AcquireError| NotChecked::Broken(error.to_string());
        let turn = turn.acquire_owned().await.map_err(closed)?;
        let _queued = self.queue.try_acquire().map_err(|_full| NotChecked::Busy)?;
        let place = Arc::clone(&self.places).acquire_owned().await;
        Ok([turn, place.map_err(closed)?])
    }

    /// Whether `password` is the one of the hash `stored`. A check that has begun keeps its place and the turn of its site until it is
    /// done, also when the visitor goes away.
    ///
    /// # Errors
    ///
    /// [`NotChecked`].
    pub async fn check(
        &self,
        attempt: Attempt,
        password: String,
        stored: String,
    ) -> Result<bool, NotChecked> {
        let place = self.place(self.turn(attempt.site)?);
        let place = tokio::time::timeout(self.max_wait, place)
            .await
            .map_err(|_late| NotChecked::Busy)??;
        tokio::task::spawn_blocking(move || {
            let _place = place;
            matches(&password, &stored)
        })
        .await
        .map_err(|error| NotChecked::Broken(error.to_string()))?
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
