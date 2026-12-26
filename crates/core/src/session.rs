//! Session lifetimes and the account vocabulary of the auth model (A-02, ADR 0005, SPEC 6).
//!
//! A session ends when it has been idle for longer than the idle timeout, or when it is older
//! than the absolute timeout, whichever comes first ([`Timeouts::evaluate`]). Both are
//! deployment configuration (`app` reads them from the environment). Times are Unix
//! milliseconds; the arithmetic saturates, so no input can overflow.
//!
//! What was made while the clock ran ahead has an age nobody knows once the clock is right again.
//! [`starts_ahead`] is the one rule for it: more than [`CLOCK_TOLERANCE_MS`] in the future is over (#43).
//!
//! [`Role`] and [`UserKind`] are the stored values of an account. The permission matrix that
//! gives the roles their meaning is A-07 (#37); this module only names them.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Milliseconds per minute.
pub const MINUTE_MS: i64 = 60_000;

/// Milliseconds per hour.
pub const HOUR_MS: i64 = 60 * MINUTE_MS;

/// How far after the clock a stored beginning may lie and still count: 60 seconds, so that the small
/// corrections of a time service end nothing.
pub const CLOCK_TOLERANCE_MS: i64 = MINUTE_MS;

/// The latest moment something that exists at `now` can have begun; for a query, the same rule as
/// [`starts_ahead`].
#[must_use]
pub const fn latest_start(now: i64) -> i64 {
    now.saturating_add(CLOCK_TOLERANCE_MS)
}

/// Whether something that is said to have begun at `started_at` comes from a clock that ran ahead and
/// was corrected since. Its lifetime would be longer by the whole error, so it is over: a session, an
/// invitation, a reset link, a sign-in challenge, an open set-up of an authenticator app.
#[must_use]
pub const fn starts_ahead(started_at: i64, now: i64) -> bool {
    started_at > latest_start(now)
}

/// How long sessions may live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// A session not used for this long ends (milliseconds).
    pub idle_ms: i64,
    /// A session ends this long after it was created, however active it is (milliseconds).
    pub absolute_ms: i64,
}

/// Default idle timeout: 8 hours.
pub const DEFAULT_IDLE_MS: i64 = 8 * HOUR_MS;

/// Default absolute timeout: 7 days.
pub const DEFAULT_ABSOLUTE_MS: i64 = 7 * 24 * HOUR_MS;

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            idle_ms: DEFAULT_IDLE_MS,
            absolute_ms: DEFAULT_ABSOLUTE_MS,
        }
    }
}

/// The state of a session at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAge {
    /// Still valid.
    Active {
        /// When it ends if it stays unused (Unix milliseconds).
        idle_expires_at: i64,
        /// When it ends at the latest (Unix milliseconds).
        absolute_expires_at: i64,
    },
    /// Unused for too long.
    IdleExpired,
    /// Older than the absolute timeout, or of an unknown age ([`starts_ahead`]).
    AbsoluteExpired,
}

impl SessionAge {
    /// Whether the session is still valid.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active { .. })
    }
}

impl Timeouts {
    /// The state of a session created at `created_at` and last used at `last_seen_at`, at
    /// `now`. A session is expired from the exact millisecond its timeout is reached. The
    /// absolute timeout wins when both are reached. A session from the future ([`starts_ahead`]) is over
    /// too: the absolute timeout is the only limit of a stolen session in constant use, and it would
    /// be longer by as much as the clock was wrong.
    #[must_use]
    pub const fn evaluate(&self, created_at: i64, last_seen_at: i64, now: i64) -> SessionAge {
        let absolute_expires_at = created_at.saturating_add(self.absolute_ms);
        let idle_expires_at = last_seen_at.saturating_add(self.idle_ms);
        if now >= absolute_expires_at || starts_ahead(created_at, now) {
            SessionAge::AbsoluteExpired
        } else if now >= idle_expires_at {
            SessionAge::IdleExpired
        } else {
            SessionAge::Active {
                idle_expires_at,
                absolute_expires_at,
            }
        }
    }

    /// Seconds from `now` until the absolute timeout (at least 0): the `Max-Age` of the
    /// session cookie, so the browser forgets it when the server would refuse it anyway.
    #[must_use]
    pub fn remaining_secs(&self, created_at: i64, now: i64) -> u64 {
        let left = created_at
            .saturating_add(self.absolute_ms)
            .saturating_sub(now);
        match u64::try_from(left) {
            Ok(millis) => millis / 1000,
            Err(_negative) => 0,
        }
    }
}

/// The role of an account (SPEC 6). Anonymous clients have no account and no role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Role {
    /// A registered user.
    User,
    /// Handles reports, takedowns and the blocklist.
    Moderator,
    /// Everything, including users, zones and settings.
    Admin,
}

/// Kind of an account (SPEC 10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum UserKind {
    /// A person who logs in interactively.
    Person,
    /// An automation account: tokens only, never a browser session.
    Service,
}

/// What proved the person when a session began (ADR 0075): enough to tell the own logins apart, and nothing about the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum SignedInWith {
    /// The password, alone or with a code; also the registration with one.
    Password,
    /// A passkey, alone or after the password.
    Passkey,
    /// The account at the identity provider.
    Provider,
}

impl SignedInWith {
    /// Every way.
    pub const ALL: [Self; 3] = [Self::Password, Self::Passkey, Self::Provider];

    /// The stored and serialised name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Passkey => "passkey",
            Self::Provider => "provider",
        }
    }

    /// Parses a stored name.
    ///
    /// # Errors
    ///
    /// [`UnknownName`] for any other text.
    pub fn parse(text: &str) -> Result<Self, UnknownName> {
        Self::ALL
            .into_iter()
            .find(|way| way.as_str() == text)
            .ok_or_else(|| UnknownName(text.to_owned()))
    }
}

/// A stored role, kind or way of a login that this build does not know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownName(pub String);

impl fmt::Display for UnknownName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown name {:?}", self.0)
    }
}

impl std::error::Error for UnknownName {}

impl Role {
    /// Every role, lowest first.
    pub const ALL: [Self; 3] = [Self::User, Self::Moderator, Self::Admin];

    /// The stored and serialised name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Moderator => "moderator",
            Self::Admin => "admin",
        }
    }

    /// Parses a stored name.
    ///
    /// # Errors
    ///
    /// [`UnknownName`] for any other text.
    pub fn parse(text: &str) -> Result<Self, UnknownName> {
        Self::ALL
            .into_iter()
            .find(|role| role.as_str() == text)
            .ok_or_else(|| UnknownName(text.to_owned()))
    }
}

impl UserKind {
    /// Every kind.
    pub const ALL: [Self; 2] = [Self::Person, Self::Service];

    /// The stored and serialised name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Service => "service",
        }
    }

    /// Parses a stored name.
    ///
    /// # Errors
    ///
    /// [`UnknownName`] for any other text.
    pub fn parse(text: &str) -> Result<Self, UnknownName> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| UnknownName(text.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Timeouts = Timeouts {
        idle_ms: 100,
        absolute_ms: 1000,
    };

    #[test]
    fn defaults() {
        let timeouts = Timeouts::default();
        assert_eq!(timeouts.idle_ms, 28_800_000);
        assert_eq!(timeouts.absolute_ms, 604_800_000);
        assert_eq!(HOUR_MS, 3_600_000);
    }

    #[test]
    fn idle_boundary() {
        assert_eq!(
            T.evaluate(0, 500, 599),
            SessionAge::Active {
                idle_expires_at: 600,
                absolute_expires_at: 1000
            }
        );
        assert_eq!(T.evaluate(0, 500, 600), SessionAge::IdleExpired);
        assert_eq!(T.evaluate(0, 500, 601), SessionAge::IdleExpired);
    }

    #[test]
    fn absolute_boundary_and_precedence() {
        assert!(T.evaluate(0, 950, 999).is_active());
        assert_eq!(T.evaluate(0, 950, 1000), SessionAge::AbsoluteExpired);
        // Both reached: the absolute timeout is reported.
        assert_eq!(T.evaluate(0, 0, 5000), SessionAge::AbsoluteExpired);
        assert!(!SessionAge::IdleExpired.is_active());
        assert!(!SessionAge::AbsoluteExpired.is_active());
    }

    #[test]
    fn a_way_of_a_login_has_one_name() {
        let names = ["password", "passkey", "provider"];
        assert_eq!(SignedInWith::ALL.map(SignedInWith::as_str), names);
        for way in SignedInWith::ALL {
            assert_eq!(SignedInWith::parse(way.as_str()), Ok(way));
            assert_eq!(serde_json::to_value(way).unwrap(), way.as_str());
        }
        for wrong in ["", "Password", "code"] {
            assert_eq!(
                SignedInWith::parse(wrong),
                Err(UnknownName(wrong.to_owned()))
            );
        }
    }

    #[test]
    fn a_session_from_the_future_is_over() {
        assert_eq!(CLOCK_TOLERANCE_MS, 60_000);
        let day = Timeouts::default();
        let created = 1_000_000;
        // As far ahead as the tolerance: it goes on.
        assert!(day.evaluate(created, created, created - 60_000).is_active());
        assert_eq!(
            day.evaluate(created, created, created - 60_001),
            SessionAge::AbsoluteExpired
        );
        // Whatever its last use says.
        assert_eq!(
            day.evaluate(created, 0, created - 60_001),
            SessionAge::AbsoluteExpired
        );
    }

    #[test]
    fn a_start_ahead_of_the_clock() {
        assert_eq!(latest_start(5), 60_005);
        for (started_at, ahead) in [(0, false), (5, false), (60_005, false), (60_006, true)] {
            assert_eq!(starts_ahead(started_at, 5), ahead, "{started_at}");
        }
        // At the ends of time nothing overflows.
        assert!(!starts_ahead(i64::MAX, i64::MAX - 1));
        assert!(starts_ahead(i64::MAX, i64::MIN));
        assert!(!starts_ahead(i64::MIN, i64::MAX));
    }

    #[test]
    fn saturates() {
        let huge = Timeouts {
            idle_ms: i64::MAX,
            absolute_ms: i64::MAX,
        };
        assert!(huge.evaluate(i64::MAX, i64::MAX, i64::MAX - 1).is_active());
        assert_eq!(
            huge.remaining_secs(i64::MAX, i64::MIN),
            9_223_372_036_854_775
        );
        assert_eq!(T.remaining_secs(i64::MIN, i64::MAX), 0);
    }

    #[test]
    fn remaining_seconds() {
        assert_eq!(T.remaining_secs(0, 0), 1);
        assert_eq!(T.remaining_secs(0, 1), 0);
        assert_eq!(T.remaining_secs(0, 999), 0);
        assert_eq!(T.remaining_secs(0, 1000), 0);
        assert_eq!(T.remaining_secs(0, 2000), 0);
        assert_eq!(T.remaining_secs(5000, 0), 6);
        let day = Timeouts::default();
        assert_eq!(day.remaining_secs(0, 0), 604_800);
    }

    #[test]
    fn roles_and_kinds() {
        for role in Role::ALL {
            assert_eq!(Role::parse(role.as_str()), Ok(role));
        }
        assert_eq!(Role::ALL.map(Role::as_str), ["user", "moderator", "admin"]);
        assert!(Role::User < Role::Moderator && Role::Moderator < Role::Admin);
        for bad in ["", "Admin", "anonymous", "root"] {
            assert_eq!(Role::parse(bad), Err(UnknownName(bad.to_owned())));
        }
        for kind in UserKind::ALL {
            assert_eq!(UserKind::parse(kind.as_str()), Ok(kind));
        }
        assert_eq!(UserKind::ALL.map(UserKind::as_str), ["person", "service"]);
        assert_eq!(UserKind::parse("bot"), Err(UnknownName("bot".to_owned())));
        assert_eq!(
            UnknownName("x".to_owned()).to_string(),
            "unknown name \"x\""
        );
        for role in Role::ALL {
            assert_eq!(
                serde_json::to_value(role).unwrap(),
                serde_json::json!(role.as_str())
            );
        }
        for kind in UserKind::ALL {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
        }
    }
}
