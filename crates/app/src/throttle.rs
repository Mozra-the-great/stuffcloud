//! The login throttles of the running app (A-03): the rules of `stuffcloud_core::throttle` on
//! bounded tables in memory. Nothing here is stored or logged; a restart forgets everything.
//!
//! - **Per client address** ([`CLIENT_RULE`], IPv6 by its /64): failed logins, wrong reset
//!   tokens and wrong current passwords of a password change. The main defence against
//!   guessing: one address gets 20 free failures, then waits that double up to 15 minutes.
//! - **Per account** ([`ACCOUNT_RULE`]): failed logins for one login name or e-mail address,
//!   counted by the normalised text that was typed (an unknown name is throttled exactly like a
//!   known one, so the throttle tells nothing about which accounts exist), and once the lookup
//!   found an account also by its internal id ([`AccountKey::Id`]), so its login name and its
//!   address share one count instead of having 10 free failures each. It slows down guessing
//!   spread over many addresses. Its cost: an attacker with several addresses can keep an
//!   account waiting. Two things bound that: the wait never exceeds 15 minutes and every
//!   attempt after it is checked again (backoff, never a lockout), and a client address that
//!   logged in to the account successfully within [`KNOWN_FOR_MS`] skips this rule (it still
//!   has its own address rule). The exemption is not granted when the address is probably that
//!   of a reverse proxy nobody listed (`stuffcloud_core::client_ip::unlisted_proxy`): it would
//!   then exempt every client behind the proxy (#146). The typed-text keys are SHA-256 hashes,
//!   so the table holds no login names or addresses.
//! - **Per account, from its own sessions** ([`AccountKey::InSession`], the same numbers as
//!   [`ACCOUNT_RULE`]): the password and code checks of a request that already carries a session
//!   of the account (a step-up, the confirmation of an authenticator, a password change;
//!   [`Throttles::reserve_in_session`]). They have a count of their own, because everybody who
//!   knows a login name can raise the account's count, and keep it raised, from any number of
//!   addresses: that must not hold back the person who is logged in (#305, ADR 0027). Only a
//!   holder of a session raises this one, no address is exempt from it, and whoever stole a
//!   session gets the guesses of the account rule from it, whatever addresses they use. A
//!   failure still counts on the account's id as well, so guesses made with a session
//!   slow the login down as before; only the opposite direction is gone. So the two counts are
//!   two budgets when the logins come first: 11 wrong logins and then 11 wrong attempts from a
//!   session are all checked, 22 at once (after that, one per wait on each side). That is the price
//!   of keeping strangers from holding back the owner (ADR 0027 addendum, #331). When every session
//!   of the account ends ("log out everywhere", a password reset), the failures of this count go
//!   with them ([`Throttles::forget_sessions`]): the thief is out, and the owner who
//!   logs in again must not wait for what the thief did. A request the thief still holds open makes
//!   no guess after that: the handlers look the session up again once the attempt has its place
//!   ([`crate::state::AppState::still_admits`], #342).
//! - **Registrations per client address** ([`REGISTER_RULE`]): every registration attempt
//!   counts; 5 are free, then waits from one minute up to an hour.
//! - **Requests for a reset link by e-mail per client address** ([`RESET_REQUEST_RULE`]): the
//!   same numbers, counted whether or not the account exists. What one account may be sent is
//!   limited in the database (one token per cool-down).
//!
//! - **Unknown API tokens per client address** ([`TOKEN_GUESS_RULE`], #300): a Bearer token that is
//!   no live token costs a lookup in the database; after 20 free ones the address has to wait, up
//!   to a minute. A table of its own, so a script with an expired token does not hold back the
//!   logins of the people behind the same address, nor they it. A refusal here is not the last
//!   word: `crate::auth` still lets the live tokens behind that address through
//!   ([`crate::tokens::LiveTokens`]), so a stranger cannot lock them out.
//!
//! - **Logins the provider could not judge, per client address** ([`PROVIDER_RULE`], #448): a provider that
//!   is down, or that does not take our client secret, is nobody's guess. Such an attempt costs the count of
//!   the logins nothing, so the login with a password, the way in for exactly that case, goes on; but it cost
//!   a request to the provider. 20 are free, then the address waits up to a minute with its logins through
//!   the provider, and the first one the provider judges again ends that. A request that hangs up while the
//!   provider is asked counts here too, not as a guess.
//!
//! - **Codes that no key can open, per account** ([`UNOPENED_RULE`], #373): while the secrets key
//!   is not usable, a code of the authenticator app cannot be judged. Such an attempt costs the
//!   address and the account nothing, because it is the fault of the server and everybody behind the
//!   address may meet it; but each one opens a write transaction. 5 are free; from the 6th on the account's next ones get the same answer without it,
//!   for a wait of 1 second that doubles up to 1 minute. Nobody is locked out by that: what is held back
//!   would have been refused anyway, and a recovery code is never asked about here.
//!
//! - **Starts of an enrolment per account** ([`ENROLMENT_RULE`], #395): every start of an authenticator
//!   app counts before its write transaction begins, whatever becomes of it, so requests that arrive
//!   at once pass no more than one after the other do. Only a session of the account with a fresh
//!   step-up gets here, so no stranger can raise the count, and nothing else asks for it: codes,
//!   recovery codes, passkeys and logins go on. It ends with the sessions of the account
//!   ([`Throttles::forget_sessions`]).
//!
//! - **Copies of the data per account** ([`EXPORT_RULE`]) and **last mails per address of a deleted account**
//!   ([`FAREWELL_RULE`], by the hash of the address), ADR 0045.
//!
//! What is counted for an account, and the addresses that are known for it, go when it is deleted
//! ([`Throttles::forget_account`]): its login name is free again, and whoever takes it must not have them.
//!
//! **Attempts are reserved before they are checked** (#145). [`Throttles::reserve_login`]
//! takes the attempt's place in the address and account counts under the same lock that reads
//! them, so attempts that are still running count like failures ([`Rule::wait_in_flight`]): a
//! key gets at most `free + 1` checks however many requests arrive at once. The
//! [`Reservation`] is settled when the answer is known: a failure is booked, a success refunds
//! the place (and forgets the account's failures), and an attempt that was never checked (the
//! hashing queue was full) is refunded. A reservation that is dropped unsettled (an error, a
//! cancelled request) counts as a failure. Only while the request still looks up whether there is
//! anything to check, it is an [`UncheckedAttempt`], which is refunded when it is dropped (#354); the
//! check itself takes a [`Reservation`], so nobody gets a free guess by hanging up.
//!
//! Each table holds at most [`CAPACITY`] keys. A full table makes room for a new key by
//! dropping a sixteenth of itself at once ([`EVICTION_SHARE`]; the scan runs once per that many
//! new keys, not on every one): keys whose window has passed first, then the fewest failures,
//! then the oldest. A key with a running attempt is never dropped, and dropping by the fewest
//! failures means a flood of fresh keys (one failure each) cannot push out the counter of an
//! account under attack. [`Throttles::sweep`] removes forgotten keys periodically. Known
//! addresses are capped per account ([`KNOWN_PER_ACCOUNT`]; the account's own oldest one makes
//! way); when the table is full a new address simply stays unknown, so logging in elsewhere
//! can never remove another account's exemption.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};
use stuffcloud_core::account::normalize_identifier;
use stuffcloud_core::client_ip::Bucket;
use stuffcloud_core::session::{HOUR_MS, MINUTE_MS};
use stuffcloud_core::throttle::{Failures, Rule};

/// Failures per client address.
pub const CLIENT_RULE: Rule = Rule {
    free: 20,
    base_ms: 1000,
    max_ms: 15 * MINUTE_MS,
    window_ms: HOUR_MS,
};

/// Failed logins per account name.
pub const ACCOUNT_RULE: Rule = Rule {
    free: 10,
    base_ms: 1000,
    max_ms: 15 * MINUTE_MS,
    window_ms: HOUR_MS,
};

/// Registration attempts per client address.
pub const REGISTER_RULE: Rule = Rule {
    free: 5,
    base_ms: MINUTE_MS,
    max_ms: HOUR_MS,
    window_ms: 6 * HOUR_MS,
};

/// Requests for a reset link by e-mail per client address: every request counts; 5 are free,
/// then waits from one minute up to an hour (the same as registrations: nobody forgets their
/// password five times in a row, and every request that gets through can cost a mail).
pub const RESET_REQUEST_RULE: Rule = Rule {
    free: 5,
    base_ms: MINUTE_MS,
    max_ms: HOUR_MS,
    window_ms: 6 * HOUR_MS,
};

/// Requests with an API token that is no live one, per client address. Nobody guesses 256 bits;
/// this bounds the lookups. The longest wait is short because the live tokens of the address are
/// never held back, and a client with an expired token should soon hear so (401) again.
pub const TOKEN_GUESS_RULE: Rule = Rule {
    free: 20,
    base_ms: 1000,
    max_ms: MINUTE_MS,
    window_ms: HOUR_MS,
};

/// Requests to the provider that gave no verdict, per client address. The longest wait is short, because a
/// provider that works again must soon be asked again.
pub const PROVIDER_RULE: Rule = Rule {
    free: 20,
    base_ms: 1000,
    max_ms: MINUTE_MS,
    window_ms: HOUR_MS,
};

/// Codes of one account that were not judged because the TOTP secret could not be opened. The
/// longest wait is short, because an app that works again must soon be asked again.
pub const UNOPENED_RULE: Rule = Rule {
    free: 5,
    base_ms: 1000,
    max_ms: MINUTE_MS,
    window_ms: HOUR_MS,
};

/// Starts of an enrolment of one account; each one writes a new secret and an audit row. Somebody who
/// scans the wrong code starts two or three times, and the longest wait is short, because what is
/// protected is the database, not a secret.
pub const ENROLMENT_RULE: Rule = Rule {
    free: 5,
    base_ms: 1000,
    max_ms: MINUTE_MS,
    window_ms: HOUR_MS,
};

/// Copies of the data of one account; each one reads all that is stored about it.
pub const EXPORT_RULE: Rule = Rule {
    free: 5,
    base_ms: MINUTE_MS,
    max_ms: HOUR_MS,
    window_ms: 6 * HOUR_MS,
};

/// Last mails to the address of deleted accounts: three in a day. Nobody confirmed the address, so
/// somebody could make and delete accounts with that of another person.
pub const FAREWELL_RULE: Rule = Rule {
    free: 2,
    base_ms: 24 * HOUR_MS,
    max_ms: 24 * HOUR_MS,
    window_ms: 24 * HOUR_MS,
};

/// A client address that logged in to an account is exempt from that account's rule for this
/// long (30 days).
pub const KNOWN_FOR_MS: i64 = 30 * 24 * HOUR_MS;

/// Most keys per table.
pub const CAPACITY: usize = 50_000;

/// Most known client addresses per account.
pub const KNOWN_PER_ACCOUNT: usize = 16;

/// A full table drops this share of its keys at once (one sixteenth).
pub const EVICTION_SHARE: usize = 16;

/// The key of the per-account rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountKey {
    /// The SHA-256 of the normalised typed text (a login name or an e-mail address, of an
    /// account or not).
    Typed([u8; 32]),
    /// The internal id of an existing account.
    Id(i64),
    /// The internal id of an existing account, for the attempts made from its own sessions.
    InSession(i64),
}

/// The throttle key of a typed account name: SHA-256 of the normalised text.
#[must_use]
pub fn account_key(typed: &str) -> AccountKey {
    AccountKey::Typed(Sha256::digest(normalize_identifier(typed).as_bytes()).into())
}

/// The throttle key of an existing account.
#[must_use]
pub const fn id_key(user_id: i64) -> AccountKey {
    AccountKey::Id(user_id)
}

/// The throttle key of the attempts made from the sessions of an account.
#[must_use]
pub const fn in_session_key(user_id: i64) -> AccountKey {
    AccountKey::InSession(user_id)
}

/// What one key has done: its failures and the attempts being checked right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Entry {
    failures: Failures,
    in_flight: u32,
}

/// How an attempt ended, for one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// It failed: one more failure.
    Failed,
    /// It was not checked or does not count: nothing changes.
    Refunded,
    /// It succeeded: the key's failures are forgotten.
    Succeeded,
}

/// One bounded table of failures.
#[derive(Debug)]
struct Table<K> {
    rule: Rule,
    capacity: usize,
    entries: Mutex<HashMap<K, Entry>>,
}

impl<K: Eq + Hash + Copy> Table<K> {
    fn new(rule: Rule, capacity: usize) -> Self {
        Self {
            rule,
            capacity,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<K, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes room for one more key in a full table (see the module documentation); `false`
    /// when every key has an attempt running.
    fn make_room(&self, entries: &mut HashMap<K, Entry>, now: i64) -> bool {
        if entries.len() < self.capacity {
            return true;
        }
        let rule = self.rule;
        let mut candidates: Vec<((bool, u32, i64), K)> = entries
            .iter()
            .filter(|(_key, entry)| entry.in_flight == 0)
            .map(|(key, entry)| {
                let failures = entry.failures;
                (
                    (
                        !rule.is_stale(failures, now),
                        failures.count,
                        failures.last_at,
                    ),
                    *key,
                )
            })
            .collect();
        let share = (self.capacity / EVICTION_SHARE)
            .max(1)
            .min(candidates.len());
        let Some(last) = share.checked_sub(1) else {
            return false;
        };
        let _partitioned = candidates.select_nth_unstable_by_key(last, |(rank, _key)| *rank);
        for (_rank, key) in candidates.iter().take(share) {
            let _dropped = entries.remove(key);
        }
        true
    }

    /// The entry of `key` as it counts at `now`, when an attempt of it may be checked and the
    /// table has room for it.
    ///
    /// A refused key keeps its failures as they count at `now`: one booked while the clock ran
    /// ahead becomes one at `now`, so that its wait runs down instead of starting again with every
    /// attempt ([`Rule::current`], #331).
    ///
    /// # Errors
    ///
    /// The wait in milliseconds.
    fn admit(&self, entries: &mut HashMap<K, Entry>, key: K, now: i64) -> Result<Entry, i64> {
        let known = entries.get_mut(&key);
        let exists = known.is_some();
        let mut entry = Entry::default();
        if let Some(known) = known {
            known.failures = self.rule.current(known.failures, now);
            entry = *known;
        }
        if let Some(wait) = self
            .rule
            .wait_in_flight(entry.failures, entry.in_flight, now)
        {
            return Err(wait);
        }
        if !exists && !self.make_room(entries, now) {
            return Err(self.rule.base_ms);
        }
        Ok(entry)
    }

    /// Takes a place for an attempt of `key` at `now`, unless it has to wait: then the wait.
    fn reserve(&self, key: K, now: i64) -> Result<(), i64> {
        let mut entries = self.lock();
        let entry = self.admit(&mut entries, key, now)?;
        let _previous = entries.insert(
            key,
            Entry {
                in_flight: entry.in_flight.saturating_add(1),
                ..entry
            },
        );
        Ok(())
    }

    /// Ends an attempt of `key` (`reserved`: whether it took a place) with `outcome` at `now`.
    fn settle(&self, key: K, reserved: bool, outcome: Outcome, now: i64) {
        let mut entries = self.lock();
        let mut entry = entries.get(&key).copied().unwrap_or_default();
        if reserved {
            entry.in_flight = entry.in_flight.saturating_sub(1);
        }
        entry.failures = match outcome {
            Outcome::Failed => self.rule.fail(entry.failures, now),
            Outcome::Refunded => entry.failures,
            Outcome::Succeeded => Failures::default(),
        };
        if entry == Entry::default() {
            let _dropped = entries.remove(&key);
        } else if entries.contains_key(&key) || self.make_room(&mut entries, now) {
            let _previous = entries.insert(key, entry);
        }
    }

    /// Counts an attempt of `key` at `now` as a failure right away, unless it has to wait:
    /// then the wait (and nothing is counted).
    fn attempt(&self, key: K, now: i64) -> Option<i64> {
        let mut entries = self.lock();
        let entry = match self.admit(&mut entries, key, now) {
            Ok(entry) => entry,
            Err(wait) => return Some(wait),
        };
        let _previous = entries.insert(
            key,
            Entry {
                failures: self.rule.fail(entry.failures, now),
                ..entry
            },
        );
        None
    }

    /// How long `key` has to wait at `now`, without taking a place.
    fn wait(&self, key: K, now: i64) -> Option<i64> {
        let mut entries = self.lock();
        let entry = entries.get_mut(&key)?;
        // Kept as it counts now, as in [`Table::admit`] (#331).
        entry.failures = self.rule.current(entry.failures, now);
        self.rule.wait(entry.failures, now)
    }

    /// Drops the keys whose window has passed and that have nothing running; returns how many.
    fn sweep(&self, now: i64) -> usize {
        let mut entries = self.lock();
        let before = entries.len();
        let rule = self.rule;
        entries.retain(|_key, entry| entry.in_flight > 0 || !rule.is_stale(entry.failures, now));
        before.saturating_sub(entries.len())
    }

    fn len(&self) -> usize {
        self.lock().len()
    }
}

/// The client addresses that logged in to each account, and when.
#[derive(Debug, Default)]
struct KnownTable {
    accounts: HashMap<AccountKey, Vec<(Bucket, i64)>>,
    pairs: usize,
    /// How many accounts were forgotten so far.
    forgotten: u64,
}

impl KnownTable {
    fn is_known(&self, account: AccountKey, client: Bucket, now: i64) -> bool {
        self.accounts.get(&account).is_some_and(|addresses| {
            addresses
                .iter()
                .any(|(bucket, at)| *bucket == client && now.saturating_sub(*at) < KNOWN_FOR_MS)
        })
    }

    fn record(&mut self, account: AccountKey, client: Bucket, now: i64, capacity: usize) {
        if let Some(addresses) = self.accounts.get_mut(&account) {
            if let Some(slot) = addresses.iter_mut().find(|(bucket, _at)| *bucket == client) {
                slot.1 = now;
                return;
            }
            if addresses.len() >= KNOWN_PER_ACCOUNT {
                if let Some(oldest) = addresses.iter_mut().min_by_key(|(_bucket, at)| *at) {
                    *oldest = (client, now);
                }
                return;
            }
        }
        if self.pairs >= capacity {
            return;
        }
        self.accounts
            .entry(account)
            .or_default()
            .push((client, now));
        self.pairs = self.pairs.saturating_add(1);
    }

    fn forget(&mut self, account: AccountKey) {
        let addresses = self.accounts.remove(&account).unwrap_or_default();
        self.pairs = self.pairs.saturating_sub(addresses.len());
    }

    fn sweep(&mut self, now: i64) -> usize {
        let before = self.pairs;
        let mut pairs = 0_usize;
        self.accounts.retain(|_account, addresses| {
            addresses.retain(|(_bucket, at)| now.saturating_sub(*at) < KNOWN_FOR_MS);
            pairs = pairs.saturating_add(addresses.len());
            !addresses.is_empty()
        });
        self.pairs = pairs;
        before.saturating_sub(pairs)
    }
}

/// All throttles of the app.
#[derive(Debug)]
pub struct Throttles {
    clients: Table<Bucket>,
    accounts: Table<AccountKey>,
    registrations: Table<Bucket>,
    reset_requests: Table<Bucket>,
    token_guesses: Table<Bucket>,
    provider_calls: Table<Bucket>,
    /// By the internal id of the account, like the next one.
    unopened: Table<i64>,
    enrolments: Table<i64>,
    exports: Table<i64>,
    farewells: Table<AccountKey>,
    known: Mutex<KnownTable>,
    capacity: usize,
}

impl Default for Throttles {
    fn default() -> Self {
        Self::with_capacity(CAPACITY)
    }
}

/// The places one attempt holds in the throttles until its answer is known; see the module
/// documentation. Dropping it unsettled books a failure.
#[derive(Debug)]
#[must_use = "an attempt that is never settled counts as a failure when it is dropped"]
pub struct Reservation<'a> {
    throttles: &'a Throttles,
    client: Bucket,
    /// [`KnownTable::forgotten`] when the attempt began.
    forgotten: u64,
    /// The account keys, and whether each took a place (a known address skips the rule).
    accounts: Vec<(AccountKey, bool)>,
    exemptions: bool,
    at: i64,
    settled: bool,
    /// How it is booked when it is dropped unsettled.
    on_drop: Outcome,
}

/// A [`Reservation`] whose password or code is not checked yet: it holds the same places, and
/// dropping it gives them back.
#[derive(Debug)]
#[must_use = "dropping it gives the place back, so nothing may be checked with it"]
pub struct UncheckedAttempt<'a>(Reservation<'a>);

impl<'a> UncheckedAttempt<'a> {
    /// The check begins: from here on a drop counts as a failure.
    pub fn checking(self) -> Reservation<'a> {
        let mut reservation = self.0;
        reservation.on_drop = Outcome::Failed;
        reservation
    }
}

impl<'a> Reservation<'a> {
    /// Nothing is checked before [`UncheckedAttempt::checking`]: until then a request that ends
    /// or is cancelled has guessed nothing, and its place is given back.
    pub const fn unchecked(mut self) -> UncheckedAttempt<'a> {
        self.on_drop = Outcome::Refunded;
        UncheckedAttempt(self)
    }

    /// Adds an account key to the attempt. A client address that logged in to the account
    /// within [`KNOWN_FOR_MS`] skips its rule (when exemptions are allowed for this attempt),
    /// but a failure still counts on it.
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when the account rule refuses the attempt; the key is then not
    /// part of it.
    pub fn add_account(&mut self, account: AccountKey, now: i64) -> Result<(), i64> {
        let exempt = self.exemptions && self.throttles.is_known(account, self.client, now);
        if !exempt {
            self.throttles.accounts.reserve(account, now)?;
        }
        self.accounts.push((account, !exempt));
        Ok(())
    }

    /// Allows or forbids known addresses to skip the account rule for this attempt (not behind
    /// an unlisted proxy; [`Throttles::reserve_login`] takes the flag directly).
    pub const fn with_exemptions(mut self, exemptions: bool) -> Self {
        self.exemptions = exemptions;
        self
    }

    /// Adds an account key that took no place and was not checked: a success forgets its
    /// failures and makes the address known for it (when exemptions are allowed). Call it only
    /// when the attempt has succeeded: a failure would count on the key like on any other. The
    /// second step of a login uses it for the names the person may type, which it does not
    /// know from the request.
    pub fn remember(&mut self, account: AccountKey) {
        self.accounts.push((account, false));
    }

    /// The attempt failed: one failure for the address and every account key.
    pub fn failed(mut self, now: i64) {
        self.settle(Outcome::Failed, Outcome::Failed, now);
    }

    /// The attempt was not checked because the second factor it carried is paused or locked: no
    /// guess was made, so the account keeps its failures, but the client address books one (a
    /// light failure, no refund). Without it a caller with a valid challenge or session could
    /// make the server open write transactions without any limit; with it an address gets
    /// [`CLIENT_RULE`]'s free attempts and then waits.
    pub fn blocked(mut self, now: i64) {
        self.settle(Outcome::Failed, Outcome::Refunded, now);
    }

    /// The attempt was not checked, or the check passed without being a login (a valid reset
    /// token, a correct current password): nothing is counted.
    pub fn refund(mut self) {
        let at = self.at;
        self.settle(Outcome::Refunded, Outcome::Refunded, at);
    }

    /// The login succeeded: the account's failures are forgotten and the client address becomes
    /// known for it (when exemptions are allowed). The address's own failures stay: logging in to
    /// one's own account must not reset the count of guesses at others.
    pub fn succeeded(mut self, now: i64) {
        self.settle(Outcome::Refunded, Outcome::Succeeded, now);
        if self.exemptions {
            let mut known = self
                .throttles
                .known
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // An account that was deleted meanwhile must not be known again under its names. Which one it was
            // is not kept; the next login makes the address known.
            if known.forgotten == self.forgotten {
                for (account, _reserved) in &self.accounts {
                    known.record(*account, self.client, now, self.throttles.capacity);
                }
            }
        }
    }

    fn settle(&mut self, client: Outcome, accounts: Outcome, now: i64) {
        if std::mem::replace(&mut self.settled, true) {
            return;
        }
        self.throttles
            .clients
            .settle(self.client, true, client, now);
        for (account, reserved) in &self.accounts {
            self.throttles
                .accounts
                .settle(*account, *reserved, accounts, now);
        }
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let at = self.at;
        self.settle(self.on_drop, self.on_drop, at);
    }
}

/// The place of one API token lookup in the count of its client address. Dropped as it is, it
/// counts as a request with an unknown token: a client that hangs up made the lookup too.
#[derive(Debug)]
#[must_use = "a lookup that is never settled counts as one of an unknown token"]
pub struct TokenLookupPlace<'a> {
    throttles: &'a Throttles,
    client: Bucket,
    at: i64,
    outcome: Outcome,
}

impl TokenLookupPlace<'_> {
    /// The token is a live one, or the lookup failed on the server's side: nothing is counted.
    /// The address keeps what was counted before.
    pub fn refund(mut self) {
        self.outcome = Outcome::Refunded;
    }
}

impl Drop for TokenLookupPlace<'_> {
    fn drop(&mut self) {
        self.throttles
            .token_guesses
            .settle(self.client, true, self.outcome, self.at);
    }
}

/// The place of one question to the provider in the count of its client address. Dropped as it is, it
/// counts: a client that hangs up made the request too.
#[derive(Debug)]
#[must_use = "a question that is never settled counts as one without a verdict"]
pub struct ProviderCall<'a> {
    throttles: &'a Throttles,
    client: Bucket,
    at: i64,
    outcome: Outcome,
}

impl ProviderCall<'_> {
    /// The provider judged the answer, whatever it said: it works, so the count ends.
    pub fn judged(mut self) {
        self.outcome = Outcome::Succeeded;
    }

    /// Nobody asked the provider: nothing is counted.
    pub fn refund(mut self) {
        self.outcome = Outcome::Refunded;
    }

    /// There was no verdict, which is known at `now`.
    pub fn failed(mut self, now: i64) {
        self.at = now;
    }
}

impl Drop for ProviderCall<'_> {
    fn drop(&mut self) {
        self.throttles
            .provider_calls
            .settle(self.client, true, self.outcome, self.at);
    }
}

impl Throttles {
    /// Throttles whose tables hold at most `capacity` keys each.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            clients: Table::new(CLIENT_RULE, capacity),
            accounts: Table::new(ACCOUNT_RULE, capacity),
            registrations: Table::new(REGISTER_RULE, capacity),
            reset_requests: Table::new(RESET_REQUEST_RULE, capacity),
            token_guesses: Table::new(TOKEN_GUESS_RULE, capacity),
            provider_calls: Table::new(PROVIDER_RULE, capacity),
            unopened: Table::new(UNOPENED_RULE, capacity),
            enrolments: Table::new(ENROLMENT_RULE, capacity),
            exports: Table::new(EXPORT_RULE, capacity),
            farewells: Table::new(FAREWELL_RULE, capacity),
            known: Mutex::new(KnownTable::default()),
            capacity,
        }
    }

    fn is_known(&self, account: AccountKey, client: Bucket, now: i64) -> bool {
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_known(account, client, now)
    }

    /// Reserves a login attempt (or a password change) for `account` from `client` at `now`.
    /// `exemptions`: whether a known address may skip the account rule (not behind an unlisted
    /// proxy).
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when a rule refuses the attempt; nothing is counted then.
    pub fn reserve_login(
        &self,
        client: Bucket,
        account: AccountKey,
        exemptions: bool,
        now: i64,
    ) -> Result<Reservation<'_>, i64> {
        let mut reservation = self.reserve_client(client, now)?;
        reservation.exemptions = exemptions;
        if let Err(wait) = reservation.add_account(account, now) {
            reservation.refund();
            return Err(wait);
        }
        Ok(reservation)
    }

    /// Reserves a check of the password or a code of the account `user_id` that a request with a
    /// session of that account asks for, from `client` at `now`. What may refuse it is the
    /// address rule and the count of the account's own sessions, never the failures of
    /// anonymous logins ([`AccountKey::Id`]), which strangers can raise at will (#305). The
    /// outcome is booked on both: a failure from a session slows logins down too, and a success
    /// forgets the failures of the account. No address becomes known by it.
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when a rule refuses the attempt; nothing is counted then.
    pub fn reserve_in_session(
        &self,
        client: Bucket,
        user_id: i64,
        now: i64,
    ) -> Result<Reservation<'_>, i64> {
        let mut reservation = self.reserve_login(client, in_session_key(user_id), false, now)?;
        // Takes no place and is not checked: only the outcome is booked on it.
        reservation.accounts.push((id_key(user_id), false));
        Ok(reservation)
    }

    /// Forgets the failures that the sessions of the account `user_id` made, and the enrolments they
    /// started; call it when all of them have ended. Attempts that are still running keep
    /// their places and are booked when they end, and the count of the logins ([`AccountKey::Id`]) stays: guesses at the password are
    /// guesses, whoever made them.
    pub fn forget_sessions(&self, user_id: i64) {
        self.accounts
            .settle(in_session_key(user_id), false, Outcome::Succeeded, 0);
        self.enrolments
            .settle(user_id, false, Outcome::Succeeded, 0);
    }

    /// Forgets everything about an account that is deleted: its counts, and the client addresses that
    /// logged in to it, also those kept under its login name and its e-mail address. A login that
    /// is still running makes none known any more.
    pub fn forget_account(&self, user_id: i64, login: &str, email: Option<&str>) {
        self.forget_sessions(user_id);
        for table in [&self.unopened, &self.exports] {
            table.settle(user_id, false, Outcome::Succeeded, 0);
        }
        let names = [Some(login), email].into_iter().flatten().map(account_key);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.forgotten = known.forgotten.wrapping_add(1);
        for key in names.chain([id_key(user_id)]) {
            self.accounts.settle(key, false, Outcome::Succeeded, 0);
            known.forget(key);
        }
    }

    /// Counts a copy of the data of the account `user_id`, unless it has to wait: then the wait.
    #[must_use]
    pub fn export_attempt(&self, user_id: i64, now: i64) -> Option<i64> {
        self.exports.attempt(user_id, now)
    }

    /// Counts a last mail to `address`, unless it had enough of them: then the wait.
    #[must_use]
    pub fn farewell_attempt(&self, address: &str, now: i64) -> Option<i64> {
        self.farewells.attempt(account_key(address), now)
    }

    /// Counts the start of an enrolment of the account `user_id`, unless it has to wait: then the
    /// wait.
    #[must_use]
    pub fn enrolment_attempt(&self, user_id: i64, now: i64) -> Option<i64> {
        self.enrolments.attempt(user_id, now)
    }

    /// Reserves an attempt that counts against the address only (a reset token).
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when the address rule refuses the attempt.
    pub fn reserve_client(&self, client: Bucket, now: i64) -> Result<Reservation<'_>, i64> {
        self.clients.reserve(client, now)?;
        let forgotten = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .forgotten;
        Ok(Reservation {
            throttles: self,
            client,
            forgotten,
            accounts: Vec::with_capacity(2),
            exemptions: false,
            at: now,
            settled: false,
            on_drop: Outcome::Failed,
        })
    }

    /// Counts a registration attempt from `client`, unless it has to wait: then the wait.
    #[must_use]
    pub fn register_attempt(&self, client: Bucket, now: i64) -> Option<i64> {
        self.registrations.attempt(client, now)
    }

    /// Counts a request for a reset link by e-mail from `client`, unless it has to wait: then
    /// the wait.
    #[must_use]
    pub fn reset_request_attempt(&self, client: Bucket, now: i64) -> Option<i64> {
        self.reset_requests.attempt(client, now)
    }

    /// Reserves the lookup of an API token from `client` at `now`.
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when the address sent too many unknown tokens (running lookups
    /// count until they are decided); nothing is counted then.
    pub fn reserve_token_lookup(
        &self,
        client: Bucket,
        now: i64,
    ) -> Result<TokenLookupPlace<'_>, i64> {
        self.token_guesses.reserve(client, now)?;
        Ok(TokenLookupPlace {
            throttles: self,
            client,
            at: now,
            outcome: Outcome::Failed,
        })
    }

    /// Reserves a question to the provider for `client` at `now`.
    ///
    /// # Errors
    ///
    /// The wait in milliseconds when the ones before got no verdict (those that are running count until they
    /// have one); nothing is counted then.
    pub fn reserve_provider(&self, client: Bucket, now: i64) -> Result<ProviderCall<'_>, i64> {
        self.provider_calls.reserve(client, now)?;
        Ok(ProviderCall {
            throttles: self,
            client,
            at: now,
            outcome: Outcome::Failed,
        })
    }

    /// How many client addresses the count of [`ProviderCall`] remembers.
    #[must_use]
    pub fn provider_clients(&self) -> usize {
        self.provider_calls.len()
    }

    /// How long a code of the account `user_id` is answered without trying, because the ones before
    /// failed for want of a key. Attempts that run at the same time do not count: with
    /// a key that works they are judged, and the account rules bound how many run at once.
    #[must_use]
    pub fn unopened_wait(&self, user_id: i64, now: i64) -> Option<i64> {
        self.unopened.wait(user_id, now)
    }

    /// A code of the account `user_id` was not judged at `now`, because the secret could not be opened.
    pub fn unopened(&self, user_id: i64, now: i64) {
        self.unopened.settle(user_id, false, Outcome::Failed, now);
    }

    /// The account `user_id` has a new secret that a key opens: its codes are judged at once.
    pub fn forget_unopened(&self, user_id: i64) {
        self.unopened.settle(user_id, false, Outcome::Succeeded, 0);
    }

    /// How many client addresses the count of unknown API tokens remembers.
    #[must_use]
    pub fn token_guess_clients(&self) -> usize {
        self.token_guesses.len()
    }

    /// Drops every key whose window has passed and every known address older than
    /// [`KNOWN_FOR_MS`]; returns how many entries went. Runs with the periodic purge.
    pub fn sweep(&self, now: i64) -> usize {
        let known = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sweep(now);
        self.clients
            .sweep(now)
            .saturating_add(self.accounts.sweep(now))
            .saturating_add(self.registrations.sweep(now))
            .saturating_add(self.reset_requests.sweep(now))
            .saturating_add(self.token_guesses.sweep(now))
            .saturating_add(self.provider_calls.sweep(now))
            .saturating_add(self.unopened.sweep(now))
            .saturating_add(self.enrolments.sweep(now))
            .saturating_add(self.exports.sweep(now))
            .saturating_add(self.farewells.sweep(now))
            .saturating_add(known)
    }

    /// The number of keys in the tables (clients, accounts, registrations, known pairs, reset
    /// requests).
    #[must_use]
    pub fn sizes(&self) -> [usize; 5] {
        [
            self.clients.len(),
            self.accounts.len(),
            self.registrations.len(),
            self.known
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pairs,
            self.reset_requests.len(),
        ]
    }
}

#[cfg(test)]
#[path = "throttle_tests.rs"]
mod tests;
