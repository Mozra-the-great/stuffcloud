//! The open passkey ceremonies (A-04, ADR 0031): a challenge that was handed out and not
//! answered yet. They are in memory only, because one lives for minutes and a restart may end it:
//! the person starts again.
//!
//! - A ceremony is found by the SHA-256 of an opaque token that only the client that started it
//!   has, and it is **taken out** by the first answer, right or wrong: a challenge works once.
//! - It says what it is for ([`Purpose`]), so an answer to a login is none to a step-up, and one
//!   started by a session is finished by that session only.
//! - Its age is checked with the clock of the app; one that seems to be from the future (the clock
//!   was set back) is dropped, never kept longer than [`CEREMONY_TTL_MS`].
//! - Their number is bounded, for each client address or session and in all. The oldest goes for
//!   a new one, never the new one: a full table refuses nobody. The ceremonies of strangers (the
//!   logins) and those of sessions are in **separate** tables, so a flood of logins that nobody
//!   finishes cannot push out the registration or step-up of a person who is logged in.

use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use stuffcloud_core::client_ip::Bucket;
use stuffcloud_core::passkey::{CEREMONY_TTL_MS, CHALLENGE_BYTES, USER_HANDLE_BYTES};
use stuffcloud_db::TokenHash;

/// Most open logins of one client address. High enough for an office behind one address.
pub const LOGINS_PER_CLIENT: usize = 64;
/// Most open registrations and step-ups of one session (tabs of one browser).
pub const CEREMONIES_PER_SESSION: usize = 4;
/// Most open ceremonies of each of the two tables.
pub const CAPACITY: usize = 4096;

/// What a ceremony is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A login that named nobody.
    Login,
    /// The second step of a login: the account whose password was right, and the hash of the
    /// challenge of that password step.
    SecondStep {
        /// The account.
        user_id: i64,
        /// The open password step.
        challenge: TokenHash,
    },
    /// The step-up of a session.
    StepUp {
        /// The session.
        session_id: i64,
    },
    /// A new passkey for the account of a session.
    Registration {
        /// The session.
        session_id: i64,
        /// The user handle the passkey is made with.
        user_handle: [u8; USER_HANDLE_BYTES],
    },
}

/// Says only which kind it is.
impl fmt::Debug for Purpose {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Login => "Login",
            Self::SecondStep { .. } => "SecondStep",
            Self::StepUp { .. } => "StepUp",
            Self::Registration { .. } => "Registration",
        })
    }
}

/// An open ceremony.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ceremony {
    /// The random challenge the authenticator signs.
    pub challenge: [u8; CHALLENGE_BYTES],
    /// What it is for.
    pub purpose: Purpose,
}

/// Leaves the challenge out.
impl fmt::Debug for Ceremony {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ceremony")
            .field("purpose", &self.purpose)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Entry<K> {
    token: TokenHash,
    owner: K,
    opened_at: i64,
    ceremony: Ceremony,
}

/// Whether a ceremony opened at `opened_at` can be finished at `now`.
fn is_open(opened_at: i64, now: i64) -> bool {
    (0..CEREMONY_TTL_MS).contains(&now.saturating_sub(opened_at))
}

/// The ceremonies of one kind of owner, oldest first.
#[derive(Debug)]
struct Table<K> {
    entries: Mutex<Vec<Entry<K>>>,
    per_owner: usize,
    capacity: usize,
}

impl<K: Copy + Eq> Table<K> {
    const fn new(per_owner: usize, capacity: usize) -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
            per_owner,
            capacity,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Entry<K>>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, token: TokenHash, owner: K, ceremony: Ceremony, now: i64) {
        let mut entries = self.lock();
        entries.retain(|entry| is_open(entry.opened_at, now));
        let own = entries.iter().filter(|entry| entry.owner == owner).count();
        let oldest = if own >= self.per_owner {
            entries.iter().position(|entry| entry.owner == owner)
        } else if entries.len() >= self.capacity {
            Some(0)
        } else {
            None
        };
        if let Some(oldest) = oldest {
            let _evicted = entries.remove(oldest);
        }
        entries.push(Entry {
            token,
            owner,
            opened_at: now,
            ceremony,
        });
    }

    fn take(&self, token: &TokenHash, now: i64) -> Option<Ceremony> {
        let mut entries = self.lock();
        let at = entries.iter().position(|entry| entry.token == *token)?;
        let entry = entries.remove(at);
        is_open(entry.opened_at, now).then_some(entry.ceremony)
    }

    fn sweep(&self, now: i64) -> usize {
        let mut entries = self.lock();
        let before = entries.len();
        entries.retain(|entry| is_open(entry.opened_at, now));
        before.saturating_sub(entries.len())
    }
}

/// Every open ceremony of the process.
#[derive(Debug)]
pub struct Ceremonies {
    logins: Table<Bucket>,
    sessions: Table<i64>,
}

impl Default for Ceremonies {
    fn default() -> Self {
        Self::with_capacity(CAPACITY)
    }
}

impl Ceremonies {
    /// Tables of at most `capacity` ceremonies each.
    #[must_use]
    pub const fn with_capacity(capacity: usize) -> Self {
        Self {
            logins: Table::new(LOGINS_PER_CLIENT, capacity),
            sessions: Table::new(CEREMONIES_PER_SESSION, capacity),
        }
    }

    /// Opens a login of a client address ([`Purpose::Login`], [`Purpose::SecondStep`]).
    pub fn open_login(&self, token: TokenHash, client: Bucket, ceremony: Ceremony, now: i64) {
        self.logins.open(token, client, ceremony, now);
    }

    /// Opens a ceremony of a session ([`Purpose::StepUp`], [`Purpose::Registration`]).
    pub fn open_in_session(&self, token: TokenHash, session_id: i64, ceremony: Ceremony, now: i64) {
        self.sessions.open(token, session_id, ceremony, now);
    }

    /// Takes an open login out: it cannot be answered again.
    pub fn take_login(&self, token: &TokenHash, now: i64) -> Option<Ceremony> {
        self.logins.take(token, now)
    }

    /// Takes an open ceremony of a session out: it cannot be answered again.
    pub fn take_in_session(&self, token: &TokenHash, now: i64) -> Option<Ceremony> {
        self.sessions.take(token, now)
    }

    /// Forgets the ceremonies nobody finished in time; returns how many.
    pub fn sweep(&self, now: i64) -> usize {
        self.logins
            .sweep(now)
            .saturating_add(self.sessions.sweep(now))
    }

    /// How many logins and how many ceremonies of sessions are open or not swept yet.
    #[must_use]
    pub fn sizes(&self) -> [usize; 2] {
        [self.logins.lock().len(), self.sessions.lock().len()]
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use stuffcloud_core::token::Token;
    use stuffcloud_db::token_hash;

    use super::*;

    fn client(last: u8) -> Bucket {
        Bucket::of(IpAddr::V4(Ipv4Addr::new(192, 0, 2, last)))
    }

    fn token(number: usize) -> TokenHash {
        let mut bytes = [0; 32];
        bytes[..8].copy_from_slice(&u64::try_from(number).unwrap().to_le_bytes());
        token_hash(&Token::from_bytes(bytes))
    }

    fn login(byte: u8) -> Ceremony {
        Ceremony {
            challenge: [byte; CHALLENGE_BYTES],
            purpose: Purpose::Login,
        }
    }

    #[test]
    fn the_numbers_of_the_design() {
        assert_eq!(LOGINS_PER_CLIENT, 64);
        assert_eq!(CEREMONIES_PER_SESSION, 4);
        assert_eq!(CAPACITY, 4096);
    }

    #[test]
    fn a_ceremony_is_taken_once() {
        let ceremonies = Ceremonies::default();
        ceremonies.open_login(token(1), client(1), login(1), 0);
        ceremonies.open_login(token(2), client(1), login(2), 0);
        assert_eq!(ceremonies.take_login(&token(3), 0), None);
        assert_eq!(ceremonies.take_login(&token(2), 0), Some(login(2)));
        assert_eq!(ceremonies.take_login(&token(2), 0), None);
        assert_eq!(ceremonies.take_login(&token(1), 0), Some(login(1)));
    }

    #[test]
    fn a_ceremony_ends_after_five_minutes_and_does_not_come_from_the_future() {
        for (now, open) in [
            (99, false),
            (100, true),
            (100 + CEREMONY_TTL_MS - 1, true),
            (100 + CEREMONY_TTL_MS, false),
        ] {
            let ceremonies = Ceremonies::default();
            ceremonies.open_login(token(1), client(1), login(1), 100);
            assert_eq!(
                ceremonies.take_login(&token(1), now).is_some(),
                open,
                "{now}"
            );
            // It is gone either way.
            assert_eq!(ceremonies.sizes(), [0, 0]);
        }
    }

    #[test]
    fn logins_and_ceremonies_of_sessions_do_not_mix() {
        let ceremonies = Ceremonies::default();
        let step_up = Ceremony {
            challenge: [3; CHALLENGE_BYTES],
            purpose: Purpose::StepUp { session_id: 7 },
        };
        ceremonies.open_login(token(1), client(1), login(1), 0);
        ceremonies.open_in_session(token(2), 7, step_up, 0);
        assert_eq!(ceremonies.sizes(), [1, 1]);
        assert_eq!(ceremonies.take_login(&token(2), 0), None);
        assert_eq!(ceremonies.take_in_session(&token(1), 0), None);
        assert_eq!(ceremonies.take_in_session(&token(2), 0), Some(step_up));
        assert_eq!(ceremonies.sizes(), [1, 0]);
    }

    #[test]
    fn an_owner_pushes_out_only_its_own_oldest() {
        let ceremonies = Ceremonies::default();
        ceremonies.open_login(token(0), client(2), login(0), 0);
        for number in 1..=LOGINS_PER_CLIENT {
            ceremonies.open_login(token(number), client(1), login(1), 0);
        }
        assert_eq!(ceremonies.sizes(), [LOGINS_PER_CLIENT + 1, 0]);
        ceremonies.open_login(token(1000), client(1), login(9), 0);
        assert_eq!(ceremonies.sizes(), [LOGINS_PER_CLIENT + 1, 0]);
        assert_eq!(ceremonies.take_login(&token(1), 0), None);
        for number in [0, 2, 1000] {
            assert!(
                ceremonies.take_login(&token(number), 0).is_some(),
                "{number}"
            );
        }
    }

    #[test]
    fn a_session_has_four() {
        let ceremonies = Ceremonies::default();
        for number in 0..5 {
            ceremonies.open_in_session(token(number), 7, login(1), 0);
        }
        assert_eq!(ceremonies.sizes(), [0, 4]);
        assert_eq!(ceremonies.take_in_session(&token(0), 0), None);
        assert!(ceremonies.take_in_session(&token(1), 0).is_some());
    }

    #[test]
    fn a_full_table_forgets_its_oldest_and_refuses_nobody() {
        let ceremonies = Ceremonies::with_capacity(3);
        for number in 0..4 {
            let from = client(u8::try_from(number).unwrap());
            ceremonies.open_login(token(number), from, login(1), 0);
        }
        assert_eq!(ceremonies.sizes(), [3, 0]);
        assert_eq!(ceremonies.take_login(&token(0), 0), None);
        for number in 1..4 {
            assert!(ceremonies.take_login(&token(number), 0).is_some());
        }
    }

    #[test]
    fn those_nobody_finished_make_room_and_are_swept() {
        let ceremonies = Ceremonies::with_capacity(2);
        ceremonies.open_login(token(1), client(1), login(1), 0);
        ceremonies.open_login(token(2), client(2), login(2), 1);
        // The first has expired, so nothing has to be pushed out.
        ceremonies.open_login(token(3), client(3), login(3), CEREMONY_TTL_MS);
        assert_eq!(ceremonies.sizes(), [2, 0]);
        ceremonies.open_in_session(token(4), 7, login(4), 0);
        assert_eq!(ceremonies.sweep(CEREMONY_TTL_MS - 1), 1);
        // That was the third: the clock went back before its start, so its age is unknown.
        assert_eq!(ceremonies.sizes(), [1, 1]);
        assert_eq!(ceremonies.sweep(CEREMONY_TTL_MS), 1);
        assert_eq!(ceremonies.sizes(), [1, 0]);
        ceremonies.open_in_session(token(5), 7, login(5), 1);
        assert_eq!(ceremonies.sweep(CEREMONY_TTL_MS + 1), 2);
        assert_eq!(ceremonies.sizes(), [0, 0]);
    }

    #[test]
    fn the_debug_output_shows_no_challenge() {
        let purposes = [
            (Purpose::Login, "Login"),
            (
                Purpose::SecondStep {
                    user_id: 1,
                    challenge: token(1),
                },
                "SecondStep",
            ),
            (Purpose::StepUp { session_id: 1 }, "StepUp"),
            (
                Purpose::Registration {
                    session_id: 1,
                    user_handle: [1; USER_HANDLE_BYTES],
                },
                "Registration",
            ),
        ];
        for (purpose, name) in purposes {
            let ceremony = Ceremony {
                challenge: [1; CHALLENGE_BYTES],
                purpose,
            };
            assert_eq!(
                format!("{ceremony:?}"),
                format!("Ceremony {{ purpose: {name}, .. }}")
            );
        }
    }
}
