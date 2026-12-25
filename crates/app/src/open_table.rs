//! What a client began and has to finish soon (a passkey ceremony, a login through the provider): a bounded
//! table in memory. Whatever is taken out is gone, so it works once; see [`crate::ceremonies`] for the
//! rules, whose tests also cover this table.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, MutexGuard, PoisonError};

use stuffcloud_db::TokenHash;

/// Whether two owners share a number of places, and how many.
pub(crate) type Share<K> = (fn(&K, &K) -> bool, usize);

/// Something open.
#[derive(Debug)]
pub(crate) struct Entry<K, V> {
    /// The hash of the secret it is found by.
    pub(crate) token: TokenHash,
    /// Whose it is.
    pub(crate) owner: K,
    /// Unix milliseconds.
    pub(crate) opened_at: i64,
    /// What was begun.
    pub(crate) value: V,
}

/// Whether something opened at `opened_at` can be finished at `now`; not when it seems to be from the
/// future (the clock was set back).
fn is_open(opened_at: i64, now: i64, ttl_ms: i64) -> bool {
    (0..ttl_ms).contains(&now.saturating_sub(opened_at))
}

/// Which entry of a full table makes way for one of `new`: the oldest of the owner who has the most, with the
/// new one counted. So whoever has one loses it only when nobody has two, and a few addresses that open
/// as many as they may do not push out the login of a stranger (#43).
fn makes_way<K: Copy + Eq + Hash, V>(entries: &[Entry<K, V>], new: K) -> Option<usize> {
    let mut open: HashMap<K, usize> = HashMap::from([(new, 1)]);
    for entry in entries {
        let own = open.entry(entry.owner).or_default();
        *own = own.saturating_add(1);
    }
    let of = |entry: &Entry<K, V>| open.get(&entry.owner).copied();
    let most = entries.iter().map(of).max()?;
    entries.iter().position(|entry| of(entry) == most)
}

/// What the owners of one kind have open, oldest first.
#[derive(Debug)]
pub(crate) struct Table<K: 'static, V> {
    entries: Mutex<Vec<Entry<K, V>>>,
    shares: &'static [Share<K>],
    capacity: usize,
    ttl_ms: i64,
}

impl<K: Copy + Eq + Hash, V> Table<K, V> {
    /// A table of at most `capacity` entries, each open for `ttl_ms`.
    pub(crate) const fn new(shares: &'static [Share<K>], capacity: usize, ttl_ms: i64) -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
            shares,
            capacity,
            ttl_ms,
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Vec<Entry<K, V>>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens one, after dropping the expired ones and those of the owners that `is_over`.
    ///
    /// Two that begin at the same moment may come in the other order than their times, so one that is
    /// younger than the new one stays. If the clock was set back, it cannot be finished and goes with the
    /// next [`Self::sweep`].
    pub(crate) fn open(&self, new: Entry<K, V>, is_over: impl Fn(&K) -> bool) {
        let mut entries = self.lock();
        entries.retain(|entry| {
            new.opened_at.saturating_sub(entry.opened_at) < self.ttl_ms && !is_over(&entry.owner)
        });
        let crowded = self.shares.iter().find_map(|(same, places)| {
            let mut own = (0..)
                .zip(entries.iter())
                .filter_map(|(at, entry): (usize, _)| same(&entry.owner, &new.owner).then_some(at));
            let oldest = own.next()?;
            (own.count().saturating_add(1) >= *places).then_some(oldest)
        });
        let leaving = crowded.or_else(|| {
            (entries.len() >= self.capacity)
                .then(|| makes_way(&entries, new.owner))
                .flatten()
        });
        if let Some(leaving) = leaving {
            let _evicted = entries.remove(leaving);
        }
        entries.push(new);
    }

    /// Takes an open one out: it cannot be finished again.
    pub(crate) fn take(&self, token: &TokenHash, now: i64) -> Option<Entry<K, V>> {
        let mut entries = self.lock();
        let at = entries.iter().position(|entry| entry.token == *token)?;
        let entry = entries.remove(at);
        is_open(entry.opened_at, now, self.ttl_ms).then_some(entry)
    }

    /// Puts one back that was taken a moment ago, as old as it was, if there is room.
    pub(crate) fn put_back(&self, entry: Entry<K, V>) {
        let mut entries = self.lock();
        if entries.len() < self.capacity {
            let at = entries.partition_point(|other| other.opened_at <= entry.opened_at);
            entries.insert(at, entry);
        }
    }

    /// Forgets those that are `is_over`.
    pub(crate) fn forget(&self, is_over: impl Fn(&Entry<K, V>) -> bool) {
        self.lock().retain(|entry| !is_over(entry));
    }

    /// Forgets those nobody finished in time; returns how many.
    pub(crate) fn sweep(&self, now: i64) -> usize {
        let mut entries = self.lock();
        let before = entries.len();
        entries.retain(|entry| is_open(entry.opened_at, now, self.ttl_ms));
        before.saturating_sub(entries.len())
    }

    /// How many are open or not swept yet.
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }
}
