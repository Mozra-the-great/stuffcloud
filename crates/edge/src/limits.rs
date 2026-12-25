//! How often somebody may try the password of a site, and how many passwords are checked at once.
//!
//! Everything is in memory and gone with the process. A client is known by a number only: a hash of its address (IPv6: of
//! its /64) and the site, under a random key of the process, so neither an address nor a name is kept.
//!
//! - **A client** has five wrong passwords for each site. After that it waits, one second first and twice as long each
//!   time, a minute at most. It is slowed down, never locked out.
//! - **A site** takes two attempts a second from everybody together, and 30 at once after a quiet time. While somebody floods it from
//!   many addresses, others may have to try again; whoever is in already notices nothing.
//! - **The process** checks a few passwords at once, because each takes the memory and time of a hash. Each side has places of its
//!   own, so nobody from the internet can keep the LAN waiting.

use std::collections::HashMap;
use std::hash::{BuildHasher as _, RandomState};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use argon2::password_hash::Error as HashError;
use argon2::{Argon2, PasswordHash, PasswordVerifier as _};
use stuffcloud_core::account::normalize_password;
use stuffcloud_core::client_ip::Bucket;
use stuffcloud_core::throttle::{Failures, Pace, Rule};
use tokio::sync::Semaphore;

/// Wrong passwords of one client for one site.
pub const CLIENT_RULE: Rule = Rule {
    free: 5,
    base_ms: 1_000,
    max_ms: 60_000,
    window_ms: 900_000,
};

/// Attempts of everybody for one site.
pub const SITE_PACE: Pace = Pace {
    interval_ms: 500,
    burst: 30,
};

/// The most clients, and the most sites, that are remembered. Beyond that the one that was quiet longest is forgotten.
pub const CAPACITY: usize = 10_000;

/// Checks that wait for a place, for each place.
const QUEUE_PER_PLACE: usize = 8;

/// The longest that a check waits for its place.
pub const MAX_WAIT: Duration = Duration::from_secs(3);

/// Whose attempt it is, as two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    client: u64,
    site: u64,
}

#[derive(Debug, Default)]
struct Tables {
    clients: HashMap<u64, Failures>,
    sites: HashMap<u64, i64>,
}

/// The attempts so far.
#[derive(Debug)]
pub struct Attempts {
    random: RandomState,
    tables: Mutex<Tables>,
    capacity: usize,
}

/// Puts `value` into `map` and keeps it at `capacity` entries: the one with the smallest `age` goes.
fn remember<V: Copy>(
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
    /// Nobody has tried anything yet; at most `capacity` clients and sites are remembered.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            random: RandomState::new(),
            tables: Mutex::default(),
            capacity,
        }
    }

    /// Admits an attempt for `host` at `now` (Unix milliseconds) and counts it as a wrong one until [`Attempts::undo`]
    /// or [`Attempts::succeeded`] says otherwise, so many at once gain nothing. Clients without an address count as one.
    ///
    /// # Errors
    ///
    /// The time to wait in milliseconds. Then nothing was counted.
    pub fn begin(&self, client: Option<IpAddr>, host: &str, now: i64) -> Result<Attempt, i64> {
        let attempt = Attempt {
            client: self.random.hash_one((client.map(Bucket::of), host)),
            site: self.random.hash_one(host),
        };
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        let Tables { clients, sites } = &mut *tables;
        clients.retain(|_, failures| {
            *failures = CLIENT_RULE.current(*failures, now);
            failures.count > 0
        });
        sites.retain(|_, spent| {
            *spent = SITE_PACE.current(*spent, now);
            !SITE_PACE.is_idle(*spent, now)
        });
        let failures = clients.get(&attempt.client).copied().unwrap_or_default();
        if let Some(wait) = CLIENT_RULE.wait(failures, now) {
            return Err(wait);
        }
        let spent = SITE_PACE.admit(sites.get(&attempt.site).copied().unwrap_or_default(), now)?;
        remember(sites, attempt.site, spent, self.capacity, |spent| *spent);
        let failures = CLIENT_RULE.fail(failures, now);
        remember(
            clients,
            attempt.client,
            failures,
            self.capacity,
            |failures| failures.last_at,
        );
        Ok(attempt)
    }

    /// The password was right: the client starts anew.
    pub fn succeeded(&self, attempt: Attempt) {
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        let _gone = tables.clients.remove(&attempt.client);
    }

    /// Nothing was checked, so it was no wrong password.
    pub fn undo(&self, attempt: Attempt) {
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(failures) = tables.clients.get_mut(&attempt.client) {
            failures.count = failures.count.saturating_sub(1);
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

/// Checks passwords, a few at once.
#[derive(Debug)]
pub struct Checks {
    places: Arc<Semaphore>,
    queue: Semaphore,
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
    /// `places` checks at once; up to eight times as many wait, each for at most `max_wait`.
    #[must_use]
    pub fn new(places: usize, max_wait: Duration) -> Self {
        Self {
            places: Arc::new(Semaphore::new(places)),
            queue: Semaphore::new(places.saturating_add(places.saturating_mul(QUEUE_PER_PLACE))),
            max_wait,
        }
    }

    /// Whether `password` is the one of the hash `stored`. A check that has begun keeps its place until it is done, also when
    /// the visitor goes away.
    ///
    /// # Errors
    ///
    /// [`NotChecked`].
    pub async fn check(&self, password: String, stored: String) -> Result<bool, NotChecked> {
        let _queued = self.queue.try_acquire().map_err(|_full| NotChecked::Busy)?;
        let place = tokio::time::timeout(self.max_wait, Arc::clone(&self.places).acquire_owned())
            .await
            .map_err(|_late| NotChecked::Busy)?
            .map_err(|closed| NotChecked::Broken(closed.to_string()))?;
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
