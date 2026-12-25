//! The open passkey ceremonies (A-04, ADR 0031): a challenge that was handed out and not
//! answered yet. They are in memory only, because one lives for minutes and a restart may end it:
//! the person starts again.
//!
//! - A ceremony is found by the SHA-256 of an opaque token that only the client that started it
//!   has, and it is **taken out** by the first answer, right or wrong: a challenge works once.
//! - It says what it is for ([`Purpose`]), so an answer to a login is none to a step-up, and one
//!   started by a session is finished by that session only.
//! - Its age is checked with the clock of the app; one that seems to be from the future (the clock
//!   was set back) cannot be answered, and the next [`Ceremonies::sweep`] drops it.
//! - Their number is bounded (`open_table.rs`), for each client address, session and account and in all. An old one
//!   goes for a new one, never the new one: a full table refuses nobody. When it is full, whoever has the most
//!   open makes way, so an address with one login loses it only when no address has two. The ceremonies of strangers
//!   (the logins) and those of sessions are in **separate** tables, so a flood of logins that nobody
//!   finishes cannot push out the registration or step-up of a person who is logged in. Nor can one
//!   account that logs in again and again: all its sessions share [`CEREMONIES_PER_ACCOUNT`] places.
//! - A ceremony of a session that has ended is worth nothing, as only that session can answer it. It
//!   is dropped when its account opens the next one ([`Ceremonies::open_in_session`]), however the
//!   session ended, or when it expires.

use std::fmt;

use stuffcloud_core::client_ip::Bucket;
use stuffcloud_core::passkey::{CEREMONY_TTL_MS, CHALLENGE_BYTES, USER_HANDLE_BYTES};
use stuffcloud_db::TokenHash;

use crate::open_table::{Entry, Share, Table};

/// Most open logins of one client address. High enough for an office behind one address.
pub const LOGINS_PER_CLIENT: usize = 64;
/// Most open registrations and step-ups of one session (tabs of one browser).
pub const CEREMONIES_PER_SESSION: usize = 4;
/// Most open registrations and step-ups of one account, over all its sessions.
pub const CEREMONIES_PER_ACCOUNT: usize = 16;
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
    StepUp,
    /// A new passkey for the account of a session.
    Registration {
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
            Self::StepUp => "StepUp",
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

/// The session that started a ceremony, and its account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Starter {
    /// The account.
    pub user_id: i64,
    /// The session.
    pub session_id: i64,
}

/// The places of a client address.
pub(crate) const LOGIN_SHARES: &[Share<Bucket>] = &[(|one, other| one == other, LOGINS_PER_CLIENT)];
/// The places of a session, then those of its account.
pub(crate) const SESSION_SHARES: &[Share<Starter>] = &[
    (|one, other| one == other, CEREMONIES_PER_SESSION),
    (
        |one, other| one.user_id == other.user_id,
        CEREMONIES_PER_ACCOUNT,
    ),
];

/// Every open ceremony of the process.
#[derive(Debug)]
pub struct Ceremonies {
    logins: Table<Bucket, Ceremony>,
    sessions: Table<Starter, Ceremony>,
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
            logins: Table::new(LOGIN_SHARES, capacity, CEREMONY_TTL_MS),
            sessions: Table::new(SESSION_SHARES, capacity, CEREMONY_TTL_MS),
        }
    }

    /// Opens a login of a client address ([`Purpose::Login`], [`Purpose::SecondStep`]).
    pub fn open_login(&self, token: TokenHash, client: Bucket, ceremony: Ceremony, now: i64) {
        let new = Entry {
            token,
            owner: client,
            opened_at: now,
            value: ceremony,
        };
        self.logins.open(new, |_client| false);
    }

    /// Opens a ceremony of a session ([`Purpose::StepUp`], [`Purpose::Registration`]). `live` are the
    /// sessions the account has now: the ceremonies of its other ones are dropped.
    pub fn open_in_session(
        &self,
        token: TokenHash,
        starter: Starter,
        live: &[i64],
        ceremony: Ceremony,
        now: i64,
    ) {
        let new = Entry {
            token,
            owner: starter,
            opened_at: now,
            value: ceremony,
        };
        self.sessions.open(new, |owner| {
            owner.user_id == starter.user_id && !live.contains(&owner.session_id)
        });
    }

    /// Takes an open login out: it cannot be answered again.
    pub fn take_login(&self, token: &TokenHash, now: i64) -> Option<Ceremony> {
        self.logins.take(token, now).map(|entry| entry.value)
    }

    /// Takes an open step-up out: it cannot be answered again. `None`, and it is gone all the same,
    /// for a ceremony of another session or purpose.
    pub fn take_step_up(
        &self,
        token: &TokenHash,
        starter: Starter,
        now: i64,
    ) -> Option<[u8; CHALLENGE_BYTES]> {
        let ceremony = self.take_of(token, starter, now)?;
        (ceremony.purpose == Purpose::StepUp).then_some(ceremony.challenge)
    }

    /// Takes an open registration out, as [`Ceremonies::take_step_up`]: its challenge and the user
    /// handle of the new passkey.
    pub fn take_registration(
        &self,
        token: &TokenHash,
        starter: Starter,
        now: i64,
    ) -> Option<([u8; CHALLENGE_BYTES], [u8; USER_HANDLE_BYTES])> {
        let ceremony = self.take_of(token, starter, now)?;
        match ceremony.purpose {
            Purpose::Registration { user_handle } => Some((ceremony.challenge, user_handle)),
            _ => None,
        }
    }

    fn take_of(&self, token: &TokenHash, starter: Starter, now: i64) -> Option<Ceremony> {
        self.sessions
            .take(token, now)
            .filter(|entry| entry.owner == starter)
            .map(|entry| entry.value)
    }

    /// Forgets the ceremonies of an account that is deleted.
    pub fn forget_account(&self, user_id: i64) {
        self.logins.forget(|entry| {
            matches!(entry.value.purpose, Purpose::SecondStep { user_id: owner, .. } if owner == user_id)
        });
        self.sessions.forget(|entry| entry.owner.user_id == user_id);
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
        [self.logins.len(), self.sessions.len()]
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use proptest::prelude::*;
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

    fn starter(user_id: i64, session_id: i64) -> Starter {
        Starter {
            user_id,
            session_id,
        }
    }

    fn step_up(byte: u8) -> Ceremony {
        Ceremony {
            challenge: [byte; CHALLENGE_BYTES],
            purpose: Purpose::StepUp,
        }
    }

    fn registration(byte: u8) -> Ceremony {
        Ceremony {
            challenge: [byte; CHALLENGE_BYTES],
            purpose: Purpose::Registration {
                user_handle: [byte; USER_HANDLE_BYTES],
            },
        }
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
        assert_eq!(CEREMONIES_PER_ACCOUNT, 16);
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
        let alice = starter(1, 7);
        ceremonies.open_login(token(1), client(1), login(1), 0);
        ceremonies.open_in_session(token(2), alice, &[7], step_up(3), 0);
        assert_eq!(ceremonies.sizes(), [1, 1]);
        assert_eq!(ceremonies.take_login(&token(2), 0), None);
        assert_eq!(ceremonies.take_step_up(&token(1), alice, 0), None);
        assert_eq!(
            ceremonies.take_step_up(&token(2), alice, 0),
            Some([3; CHALLENGE_BYTES])
        );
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
        let (one, other) = (starter(1, 7), starter(1, 8));
        ceremonies.open_in_session(token(9), other, &[7, 8], step_up(1), 0);
        for number in 0..5 {
            ceremonies.open_in_session(token(number), one, &[7, 8], step_up(1), 0);
        }
        assert_eq!(ceremonies.sizes(), [0, 5]);
        assert_eq!(ceremonies.take_step_up(&token(0), one, 0), None);
        assert!(ceremonies.take_step_up(&token(1), one, 0).is_some());
        assert!(ceremonies.take_step_up(&token(9), other, 0).is_some());
    }

    #[test]
    fn an_account_has_sixteen_and_pushes_out_only_its_own_oldest() {
        let ceremonies = Ceremonies::default();
        let live: Vec<i64> = (0..100).collect();
        let bob = starter(2, 500);
        ceremonies.open_in_session(token(1000), bob, &[500], step_up(1), 0);
        // Three each, so no session is at its own limit.
        for number in 0..=CEREMONIES_PER_ACCOUNT {
            let session = i64::try_from(number / 3).unwrap();
            ceremonies.open_in_session(token(number), starter(1, session), &live, step_up(1), 0);
        }
        assert_eq!(ceremonies.sizes(), [0, CEREMONIES_PER_ACCOUNT + 1]);
        assert_eq!(ceremonies.take_step_up(&token(0), starter(1, 0), 0), None);
        for number in 1..=CEREMONIES_PER_ACCOUNT {
            let alice = starter(1, i64::try_from(number / 3).unwrap());
            assert!(
                ceremonies.take_step_up(&token(number), alice, 0).is_some(),
                "{number}"
            );
        }
        assert!(ceremonies.take_step_up(&token(1000), bob, 0).is_some());
    }

    #[test]
    fn a_deleted_account_loses_its_ceremonies() {
        let ceremonies = Ceremonies::default();
        let second = |user_id: i64| Ceremony {
            challenge: [1; CHALLENGE_BYTES],
            purpose: Purpose::SecondStep {
                user_id,
                challenge: token(9),
            },
        };
        ceremonies.open_login(token(1), client(1), login(1), 0);
        ceremonies.open_login(token(2), client(1), second(1), 0);
        ceremonies.open_login(token(3), client(1), second(2), 0);
        ceremonies.open_in_session(token(4), starter(1, 7), &[7], step_up(1), 0);
        ceremonies.open_in_session(token(5), starter(2, 8), &[8], step_up(1), 0);
        ceremonies.forget_account(1);
        assert_eq!(ceremonies.sizes(), [2, 1]);
        assert!(ceremonies.take_login(&token(2), 0).is_none());
        assert!(ceremonies.take_login(&token(1), 0).is_some());
        assert!(ceremonies.take_login(&token(3), 0).is_some());
        assert!(
            ceremonies
                .take_step_up(&token(5), starter(2, 8), 0)
                .is_some()
        );
    }

    /// #400: an account that logs in, starts four ceremonies and logs in again filled the table.
    #[test]
    fn one_account_cannot_fill_the_table() {
        let ceremonies = Ceremonies::default();
        let bob = starter(2, 5000);
        ceremonies.open_in_session(token(9999), bob, &[5000], registration(1), 0);
        for round in 0..1100_i64 {
            for step in 0..4 {
                let number = usize::try_from(round * 4 + step).unwrap();
                let alice = starter(1, round);
                ceremonies.open_in_session(token(number), alice, &[round], step_up(1), 0);
            }
        }
        // The ceremonies of the sessions before are gone.
        assert_eq!(ceremonies.sizes(), [0, 1 + CEREMONIES_PER_SESSION]);
        assert!(ceremonies.take_registration(&token(9999), bob, 0).is_some());
    }

    #[test]
    fn a_new_ceremony_drops_those_of_the_ended_sessions_of_its_account_only() {
        let ceremonies = Ceremonies::default();
        let (ended, kept, bob) = (starter(1, 7), starter(1, 8), starter(2, 9));
        for (number, owner) in [(1, ended), (2, kept), (3, bob)] {
            let live = [owner.session_id, 7];
            ceremonies.open_in_session(token(number), owner, &live, step_up(1), 0);
        }
        assert_eq!(ceremonies.sizes(), [0, 3]);
        ceremonies.open_in_session(token(4), kept, &[8], step_up(1), 0);
        assert_eq!(ceremonies.sizes(), [0, 3]);
        assert_eq!(ceremonies.take_step_up(&token(1), ended, 0), None);
        for (number, owner) in [(2, kept), (3, bob), (4, kept)] {
            assert!(
                ceremonies.take_step_up(&token(number), owner, 0).is_some(),
                "{number}"
            );
        }
    }

    #[test]
    fn a_ceremony_answers_its_own_purpose_session_and_account_only() {
        let alice = starter(1, 7);
        for other in [alice, starter(1, 8), starter(2, 7)] {
            let is_own = other == alice;
            let ceremonies = Ceremonies::default();
            let open = |number, ceremony| {
                ceremonies.open_in_session(token(number), alice, &[7], ceremony, 0);
            };
            open(1, step_up(1));
            open(2, registration(2));
            open(3, step_up(3));
            open(4, registration(4));
            assert_eq!(
                ceremonies.take_step_up(&token(1), other, 0),
                is_own.then_some([1; CHALLENGE_BYTES])
            );
            assert_eq!(
                ceremonies.take_registration(&token(2), other, 0),
                is_own.then_some(([2; CHALLENGE_BYTES], [2; USER_HANDLE_BYTES]))
            );
            assert_eq!(ceremonies.take_registration(&token(3), other, 0), None);
            assert_eq!(ceremonies.take_step_up(&token(4), other, 0), None);
            // Each was taken out, right or wrong.
            assert_eq!(ceremonies.sizes(), [0, 0]);
        }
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

    /// #43: 64 addresses with 64 open logins each filled the table and pushed out everybody else's.
    #[test]
    fn a_few_addresses_do_not_push_out_the_login_of_a_stranger() {
        let ceremonies = Ceremonies::with_capacity(5);
        ceremonies.open_login(token(0), client(9), login(0), 0);
        for number in 1..=3 {
            ceremonies.open_login(token(number), client(1), login(1), 0);
        }
        ceremonies.open_login(token(4), client(2), login(1), 0);
        // Full. The first address has the most, so its oldest goes, whoever comes.
        ceremonies.open_login(token(5), client(3), login(1), 0);
        assert_eq!(ceremonies.take_login(&token(1), 0), None);
        // Two and two with the new one: the oldest of all those goes, and it is not the stranger's.
        ceremonies.open_login(token(6), client(3), login(1), 0);
        assert_eq!(ceremonies.sizes(), [5, 0]);
        assert_eq!(ceremonies.take_login(&token(2), 0), None);
        for number in [0, 3, 4, 5, 6] {
            assert!(
                ceremonies.take_login(&token(number), 0).is_some(),
                "{number}"
            );
        }
    }

    /// The new one counts: an address that already has one gives that up before somebody else loses theirs.
    #[test]
    fn whoever_comes_again_makes_room_from_its_own() {
        let ceremonies = Ceremonies::with_capacity(3);
        for number in 0..3 {
            let from = client(u8::try_from(number).unwrap());
            ceremonies.open_login(token(number), from, login(1), 0);
        }
        ceremonies.open_login(token(3), client(2), login(1), 0);
        assert_eq!(ceremonies.take_login(&token(2), 0), None);
        for number in [0, 1, 3] {
            assert!(
                ceremonies.take_login(&token(number), 0).is_some(),
                "{number}"
            );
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
        ceremonies.open_in_session(token(4), starter(1, 7), &[7], step_up(4), 0);
        assert_eq!(ceremonies.sweep(CEREMONY_TTL_MS - 1), 1);
        // That was the third: the clock went back before its start, so its age is unknown.
        assert_eq!(ceremonies.sizes(), [1, 1]);
        assert_eq!(ceremonies.sweep(CEREMONY_TTL_MS), 1);
        assert_eq!(ceremonies.sizes(), [1, 0]);
        ceremonies.open_in_session(token(5), starter(1, 7), &[7], step_up(5), 1);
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
            (Purpose::StepUp, "StepUp"),
            (
                Purpose::Registration {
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

    /// A thing that happens to the ceremonies. Accounts, sessions and tokens are small numbers, so
    /// the steps meet; session `n` belongs to account `n % 2`.
    #[derive(Debug, Clone, Copy)]
    enum Step {
        Login {
            client: u8,
        },
        Confirm {
            session: i64,
        },
        Register {
            session: i64,
        },
        /// Any token is tried as any purpose by any session.
        TakeLogin {
            token: usize,
        },
        TakeConfirm {
            token: usize,
            session: i64,
        },
        TakeRegistration {
            token: usize,
            session: i64,
        },
        End {
            session: i64,
        },
        Wait {
            millis: i64,
        },
        Sweep,
    }

    fn steps() -> impl Strategy<Value = Vec<Step>> {
        let session = 0..12_i64;
        let token = 0..60_usize;
        let step = prop_oneof![
            2 => (0..3_u8).prop_map(|client| Step::Login { client }),
            3 => session.clone().prop_map(|session| Step::Confirm { session }),
            3 => session.clone().prop_map(|session| Step::Register { session }),
            1 => token.clone().prop_map(|token| Step::TakeLogin { token }),
            2 => (token.clone(), session.clone())
                .prop_map(|(token, session)| Step::TakeConfirm { token, session }),
            2 => (token, session.clone())
                .prop_map(|(token, session)| Step::TakeRegistration { token, session }),
            1 => session.prop_map(|session| Step::End { session }),
            1 => (0..=CEREMONY_TTL_MS).prop_map(|millis| Step::Wait { millis }),
            1 => Just(Step::Sweep),
        ];
        proptest::collection::vec(step, 1..120)
    }

    /// What the test knows of a ceremony it opened.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Login,
        StepUp(i64),
        Registration(i64),
    }

    fn owner_of(session: i64) -> Starter {
        starter(session % 2, session)
    }

    proptest! {
        /// However many logins a few addresses open: another one's only login stays, as long as the table
        /// has more places than there are addresses.
        #[test]
        fn a_single_login_survives_any_flood_of_fewer_addresses(
            flood in proptest::collection::vec(0..7_u8, 0..200),
        ) {
            let ceremonies = Ceremonies::with_capacity(8);
            ceremonies.open_login(token(9999), client(200), login(7), 0);
            for (number, from) in flood.into_iter().enumerate() {
                ceremonies.open_login(token(number), client(from), login(1), 0);
                prop_assert!(ceremonies.sizes()[0] <= 8);
            }
            prop_assert_eq!(ceremonies.take_login(&token(9999), 0), Some(login(7)));
        }

        /// Whatever happens in whatever order: an answer is accepted at most once, within five
        /// minutes, for the purpose, session and account it was started for; and nobody has more
        /// places than their share. (An accepted one was opened: the challenge is its number.)
        #[test]
        fn a_ceremony_is_answered_once_and_only_for_what_it_was_started_for(steps in steps()) {
            const ROOM: usize = 24;
            let ceremonies = Ceremonies::with_capacity(ROOM);
            // By number: what it is, when it was opened, whether it was tried.
            let mut opened: Vec<(Kind, i64, bool)> = Vec::new();
            let mut live: Vec<i64> = (0..12).collect();
            let mut now = 0_i64;
            for step in steps {
                let number = opened.len();
                let byte = u8::try_from(number).unwrap();
                match step {
                    Step::Login { client: from } => {
                        ceremonies.open_login(token(number), client(from), login(byte), now);
                        opened.push((Kind::Login, now, false));
                    }
                    Step::Confirm { session } | Step::Register { session } => {
                        // A session that ended opens nothing: its request is refused before.
                        if !live.contains(&session) {
                            continue;
                        }
                        let (ceremony, kind) = if matches!(step, Step::Confirm { .. }) {
                            (step_up(byte), Kind::StepUp(session))
                        } else {
                            (registration(byte), Kind::Registration(session))
                        };
                        let owner = owner_of(session);
                        ceremonies.open_in_session(token(number), owner, &live, ceremony, now);
                        opened.push((kind, now, false));
                        // It is the newest, so it never makes way for itself.
                        prop_assert!(ceremonies.sessions.lock().iter().any(|e| e.token == token(number)));
                        prop_assert!(ceremonies.sessions.lock().iter().all(
                            |e| e.owner.user_id != owner.user_id || live.contains(&e.owner.session_id)
                        ));
                    }
                    Step::TakeLogin { token: at }
                    | Step::TakeConfirm { token: at, .. }
                    | Step::TakeRegistration { token: at, .. } => {
                        let (taken, asked) = match step {
                            Step::TakeConfirm { session, .. } => (
                                ceremonies.take_step_up(&token(at), owner_of(session), now),
                                Kind::StepUp(session),
                            ),
                            Step::TakeRegistration { session, .. } => (
                                ceremonies
                                    .take_registration(&token(at), owner_of(session), now)
                                    .map(|(challenge, _handle)| challenge),
                                Kind::Registration(session),
                            ),
                            _ => (
                                ceremonies.take_login(&token(at), now).map(|c| c.challenge),
                                Kind::Login,
                            ),
                        };
                        if let Some(challenge) = taken {
                            prop_assert_eq!(challenge, [u8::try_from(at).unwrap(); CHALLENGE_BYTES]);
                            let (kind, since, tried) = opened[at];
                            prop_assert_eq!(kind, asked);
                            prop_assert!(!tried);
                            prop_assert!(now.saturating_sub(since) < CEREMONY_TTL_MS);
                        }
                        // Tried in its own table, it is gone whatever the answer was.
                        if let Some(entry) = opened.get_mut(at)
                            && (entry.0 == Kind::Login) == (asked == Kind::Login)
                        {
                            entry.2 = true;
                        }
                    }
                    Step::End { session } => live.retain(|other| *other != session),
                    Step::Wait { millis } => now = now.saturating_add(millis),
                    Step::Sweep => {
                        let _gone = ceremonies.sweep(now);
                        prop_assert!(ceremonies.sessions.lock().iter().all(|e| now.saturating_sub(e.opened_at) < CEREMONY_TTL_MS));
                    }
                }
                let [logins, sessions] = ceremonies.sizes();
                prop_assert!(logins <= ROOM && sessions <= ROOM);
                for user_id in 0..2 {
                    let own = ceremonies.sessions.lock().iter().filter(|e| e.owner.user_id == user_id).count();
                    prop_assert!(own <= CEREMONIES_PER_ACCOUNT);
                }
                for session in 0..12 {
                    let own = ceremonies.sessions.lock().iter().filter(|e| e.owner.session_id == session).count();
                    prop_assert!(own <= CEREMONIES_PER_SESSION);
                }
            }
        }

        /// The first of four in a session is still there after the other three.
        #[test]
        fn a_right_answer_in_time_is_accepted(
            before in 0..CEREMONIES_PER_SESSION,
            wait in 0..CEREMONY_TTL_MS,
            is_registration in any::<bool>(),
        ) {
            let ceremonies = Ceremonies::default();
            let alice = starter(1, 7);
            let ceremony = if is_registration { registration(9) } else { step_up(9) };
            ceremonies.open_in_session(token(99), alice, &[7], ceremony, 0);
            for number in 0..before {
                ceremonies.open_in_session(token(number), alice, &[7], step_up(1), wait);
            }
            let is_accepted = if is_registration {
                ceremonies.take_registration(&token(99), alice, wait).is_some()
            } else {
                ceremonies.take_step_up(&token(99), alice, wait).is_some()
            };
            prop_assert!(is_accepted);
        }
    }
}
