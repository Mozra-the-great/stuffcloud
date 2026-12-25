//! The second factor of an account (A-05, SPEC 6, ADR 0020): what a person types, the request
//! documents of its endpoints and the time rules of the sign-in challenge and of step-up.
//!
//! - [`SecondFactor`] is what the second step of a login and of a step-up takes: a six-digit
//!   code from the authenticator app ([`crate::totp`]) or a recovery code ([`crate::recovery`]).
//!   The two cannot be confused: a code has six digits, a recovery code sixteen symbols.
//! - A **sign-in challenge** is what the password step of a login hands out when the account has
//!   a second factor: an opaque token, valid for [`CHALLENGE_TTL_MS`], good for
//!   [`MAX_CHALLENGE_FAILURES`] wrong codes or passkeys and for one success, at most
//!   [`MAX_CHALLENGES_PER_USER`] open at a time per account.
//! - **Step-up** is a mark on a session: the person entered the password (and the second factor)
//!   again, or confirmed a passkey, at `stepped_up_at`. It counts for [`STEP_UP_MS`]; [`step_up_active`] is the one place
//!   that says whether it still does. Which routes need it is declared with the route
//!   (`Requirement::StepUp` in [`crate::policy`]).
//! - **Wrong codes in a row** are counted per account and for good (ADR 0020 addendum, #283): the
//!   first [`FREE_FAILURES`] cost nothing, then the authenticator app is paused for a wait that
//!   doubles from [`FAILURE_WAIT_BASE_MS`] up to [`FAILURE_WAIT_MAX_MS`], and at
//!   [`LOCK_AFTER_FAILURES`] it is locked until a recovery code (or the operator) clears it.
//!   [`standing`] says which of the three an account is in, [`next_failures`] and [`alert`] are
//!   the transitions. Only a right second factor resets the count.
//! - **A rolling cap** on wrong *codes of the authenticator app* (ADR 0020 addendum, #289): at
//!   most [`CAP_WRONG_CODES`] in any [`CAP_WINDOW_MS`], whatever the owner's right codes in
//!   between did to the count above. [`in_window`] is the one rule: it says how many wrong codes
//!   lie in the window and, when the cap is reached, how long until the oldest one that counts
//!   leaves it.

use std::fmt;

use serde::Deserialize;

use crate::account::{MAX_PASSWORD_BYTES, bounded, token_field};
use crate::body::Action;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::recovery::RecoveryCode;
use crate::session::{HOUR_MS, MINUTE_MS, starts_ahead};
use crate::throttle::{Failures, Rule};
use crate::totp::Code;

/// How long a sign-in challenge is valid: 5 minutes.
pub const CHALLENGE_TTL_MS: i64 = 5 * MINUTE_MS;

/// How long an authenticator that was started and not yet confirmed waits for its first code:
/// 15 minutes (ADR 0020 addendum, #284). Long enough to find the phone, scan the code and type
/// the digits; short enough that a forgotten secret does not linger in the database.
pub const PENDING_TOTP_TTL_MS: i64 = 15 * MINUTE_MS;

/// How many wrong codes and refused passkeys, together, end a challenge.
pub const MAX_CHALLENGE_FAILURES: u32 = 5;

/// How many challenges an account has open at once; a new one beyond it ends the oldest.
pub const MAX_CHALLENGES_PER_USER: usize = 5;

/// How long a step-up counts: 5 minutes.
pub const STEP_UP_MS: i64 = 5 * MINUTE_MS;

/// The longest text of a code of either kind that the endpoints take, in bytes.
pub const MAX_CODE_BYTES: usize = 64;

/// Wrong second factors in a row (since the last right one) that cost nothing: the five of one
/// challenge.
pub const FREE_FAILURES: u32 = MAX_CHALLENGE_FAILURES;

/// The wait after the first wrong code beyond the free ones: 1 minute; it doubles with every
/// further one.
pub const FAILURE_WAIT_BASE_MS: i64 = MINUTE_MS;

/// The longest wait: 6 hours (reached with the 15th wrong code in a row).
pub const FAILURE_WAIT_MAX_MS: i64 = 6 * HOUR_MS;

/// The number of wrong second factors in a row at which the authenticator app is locked for
/// sign-in and step-up: only a recovery code (or the operator's `2fa-reset`) helps from then
/// on. NIST SP 800-63B section 5.2.2 allows at most 100 consecutive failed attempts.
pub const LOCK_AFTER_FAILURES: u32 = 20;

/// The length of the rolling window of the cap on wrong codes of the authenticator app: 24
/// hours (ADR 0020 addendum, #289).
pub const CAP_WINDOW_MS: i64 = 24 * HOUR_MS;

/// How many wrong codes of the authenticator app are checked in any [`CAP_WINDOW_MS`]: the tenth
/// is the last one that is. Unlike the count of wrong ones in a row, a right second factor does
/// not clear it, so an owner who logs in often does not give a guesser a new budget with every
/// login: at 3 chances in 10^6 per guess, 10 a day are about 1.1 % a year.
pub const CAP_WRONG_CODES: usize = 10;

/// The rule of the waits. The count is never forgotten with time (the window cannot pass), only
/// a right second factor resets it.
const FAILURE_RULE: Rule = Rule {
    free: FREE_FAILURES,
    base_ms: FAILURE_WAIT_BASE_MS,
    max_ms: FAILURE_WAIT_MAX_MS,
    window_ms: i64::MAX,
};

/// Whether the authenticator app may be tried now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Yes.
    Open,
    /// Not yet: the wrong codes in a row have made it wait, this many milliseconds more.
    Paused {
        /// Milliseconds until the next code is checked (at least 1).
        wait_ms: i64,
    },
    /// No: [`LOCK_AFTER_FAILURES`] wrong codes in a row. Recovery codes still work.
    Locked,
}

/// The standing of an account after `failures` wrong second factors in a row, the last at
/// `last_failed_at` (Unix milliseconds), at `now`.
#[must_use]
pub fn standing(failures: u32, last_failed_at: i64, now: i64) -> Standing {
    if failures >= LOCK_AFTER_FAILURES {
        return Standing::Locked;
    }
    FAILURE_RULE
        .wait(
            Failures {
                count: failures,
                last_at: last_failed_at,
            },
            now,
        )
        .map_or(Standing::Open, |wait_ms| Standing::Paused { wait_ms })
}

/// The wrong codes of the authenticator app of an account in the rolling window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Window {
    /// How many of the given times lie inside the window.
    pub count: usize,
    /// `Some`: the cap is reached and no code is checked for this many more milliseconds (at
    /// least 1), until the [`CAP_WRONG_CODES`]th newest wrong code leaves the window.
    pub wait_ms: Option<i64>,
}

/// What the wrong codes of the authenticator app that were given at `failed_at` (Unix
/// milliseconds, in any order, for example only the newest [`CAP_WRONG_CODES`] of an account)
/// mean at `now`. A wrong code counts from the millisecond it was given until
/// [`CAP_WINDOW_MS`] later: it still counts at `at + CAP_WINDOW_MS - 1` and is forgotten at
/// `at + CAP_WINDOW_MS`. A time after `now` (a clock that went back) counts like `now`: such a clock
/// does not give the budget back, and the wait is never longer than [`CAP_WINDOW_MS`] (#342).
#[must_use]
pub fn in_window(failed_at: &[i64], now: i64) -> Window {
    let since = now.saturating_sub(CAP_WINDOW_MS);
    let mut inside: Vec<i64> = failed_at
        .iter()
        .copied()
        .filter(|at| *at > since)
        .map(|at| at.min(now))
        .collect();
    inside.sort_unstable_by(|a, b| b.cmp(a));
    let wait_ms = inside
        .get(CAP_WRONG_CODES.saturating_sub(1))
        .map(|oldest| oldest.saturating_add(CAP_WINDOW_MS).saturating_sub(now));
    Window {
        count: inside.len(),
        wait_ms,
    }
}

/// The count after one more wrong second factor: it stops at [`LOCK_AFTER_FAILURES`].
#[must_use]
pub const fn next_failures(failures: u32) -> u32 {
    if failures >= LOCK_AFTER_FAILURES {
        LOCK_AFTER_FAILURES
    } else {
        failures.saturating_add(1)
    }
}

/// What the owner of an account is told about its wrong codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureAlert {
    /// The free failures are used up: the authenticator app is paused now and again after each
    /// wrong code.
    Paused,
    /// The authenticator app is locked.
    Locked,
}

/// The alert that a change of the count from `before` to `after` wrong codes in a row causes:
/// one when the count passes [`FREE_FAILURES`], one when it reaches [`LOCK_AFTER_FAILURES`],
/// never a second one for the same crossing, so an attacker cannot make the mailer send more
/// than two mails between two right codes.
#[must_use]
pub const fn alert(before: u32, after: u32) -> Option<FailureAlert> {
    if before < LOCK_AFTER_FAILURES && after >= LOCK_AFTER_FAILURES {
        Some(FailureAlert::Locked)
    } else if before <= FREE_FAILURES && after > FREE_FAILURES {
        Some(FailureAlert::Paused)
    } else {
        None
    }
}

/// When a pending authenticator started at `started_at` stops waiting for a code (Unix
/// milliseconds).
#[must_use]
pub const fn pending_totp_expires_at(started_at: i64) -> i64 {
    started_at.saturating_add(PENDING_TOTP_TTL_MS)
}

/// Whether a pending authenticator started at `started_at` has run out at `now`: the
/// millisecond of [`pending_totp_expires_at`] is the first one that is too late. One that was
/// started while the clock ran ahead has run out as well ([`starts_ahead`]): it would wait for as long
/// as the clock was wrong.
#[must_use]
pub const fn pending_totp_expired(started_at: i64, now: i64) -> bool {
    now >= pending_totp_expires_at(started_at) || starts_ahead(started_at, now)
}

/// When a step-up made at `stepped_up_at` ends (Unix milliseconds).
#[must_use]
pub const fn step_up_expires_at(stepped_up_at: i64) -> i64 {
    stepped_up_at.saturating_add(STEP_UP_MS)
}

/// Whether a session that stepped up at `stepped_up_at` (`None`: never) has a valid step-up at
/// `now`. The first millisecond counts, the millisecond of [`step_up_expires_at`] does not, and
/// a clock that went back before the step-up does not make it valid.
#[must_use]
pub const fn step_up_active(stepped_up_at: Option<i64>, now: i64) -> bool {
    match stepped_up_at {
        Some(at) => now >= at && now < step_up_expires_at(at),
        None => false,
    }
}

/// Until when a session counts as freshly authenticated at `now` (Unix milliseconds), or `None`
/// when it does not any more. The person proved who they are when the session was created (the
/// password, and the second factor if the account has one, or a passkey) and at every step-up, so the latest of
/// these proofs starts the window of [`STEP_UP_MS`]. A step-up always comes after the login, so
/// its mark counts whenever there is one, also when the clock was set back in between and the
/// mark is the smaller number (#305): right after a step-up the session is fresh until
/// [`step_up_expires_at`], whatever the clock said at the login.
#[must_use]
pub fn fresh_until(created_at: i64, stepped_up_at: Option<i64>, now: i64) -> Option<i64> {
    let proof = stepped_up_at.unwrap_or(created_at);
    step_up_active(Some(proof), now).then(|| step_up_expires_at(proof))
}

/// The step-up mark of a session whose login and step-ups prove nothing any more: a time so long
/// ago that [`step_up_active`] is never true for it. It is a mark and not `None`, because without
/// one the login counts.
pub const NO_PROOF: i64 = i64::MIN;

/// Whether the proof that [`fresh_until`] looks at lies after `now`: it was made while the clock
/// ran ahead, and the clock was corrected since. It does not count now, but it would again when
/// the time comes, five minutes long and for whoever holds the session then; a lookup that sees
/// it replaces it with [`NO_PROOF`] (#331).
#[must_use]
pub fn proof_is_ahead(created_at: i64, stepped_up_at: Option<i64>, now: i64) -> bool {
    stepped_up_at.unwrap_or(created_at) > now
}

/// What a person types as the second factor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecondFactor {
    /// The six digits of the authenticator app.
    Totp(Code),
    /// A recovery code.
    Recovery(RecoveryCode),
}

/// Why a text is neither kind of code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecondFactorError;

impl fmt::Display for SecondFactorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the code is neither six digits from the authenticator app nor a recovery code")
    }
}

impl std::error::Error for SecondFactorError {}

impl SecondFactor {
    /// Sorts what was typed: six digits (spaces ignored) are a code, anything else must be a
    /// recovery code.
    ///
    /// # Errors
    ///
    /// [`SecondFactorError`] when it is neither.
    pub fn parse(text: &str) -> Result<Self, SecondFactorError> {
        Code::parse(text).map_or_else(
            |_not_a_code| {
                RecoveryCode::parse(text)
                    .map(Self::Recovery)
                    .map_err(|_neither| SecondFactorError)
            },
            |code| Ok(Self::Totp(code)),
        )
    }
}

/// The field error of a second-factor text that does not parse.
fn code_field(text: &str, field: &str, errors: &mut Vec<FieldError>) {
    if text.len() > MAX_CODE_BYTES {
        errors.push(FieldError::new(
            JsonPointer::root().key(field),
            FieldErrorCode::InvalidValue,
            format!("{field} must have at most {MAX_CODE_BYTES} bytes"),
        ));
    } else if let Err(error) = SecondFactor::parse(text) {
        errors.push(FieldError::new(
            JsonPointer::root().key(field),
            FieldErrorCode::InvalidValue,
            error.to_string(),
        ));
    }
}

/// `POST /api/v1/auth/login/second-factor`: the second step of a login.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SecondFactorLoginRequest {
    /// The challenge the password step answered with.
    pub challenge: String,
    /// The six digits of the authenticator app, or a recovery code.
    #[cfg_attr(feature = "openapi", schema(example = "123456"))]
    pub code: String,
}

/// Shows no field: the challenge and the code complete a login.
impl fmt::Debug for SecondFactorLoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecondFactorLoginRequest")
            .finish_non_exhaustive()
    }
}

impl Action for SecondFactorLoginRequest {
    const REQUIRED: &'static [&'static str] = &["challenge", "code"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        token_field(&self.challenge, "challenge", &mut errors);
        code_field(&self.code, "code", &mut errors);
        errors
    }
}

/// `POST /api/v1/account/totp/confirm`: the first code from the new authenticator app.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TotpConfirmRequest {
    /// The six digits the authenticator app shows now.
    #[cfg_attr(feature = "openapi", schema(example = "123456"))]
    pub code: String,
}

/// Shows no field: the code is a live one of the authenticator app.
impl fmt::Debug for TotpConfirmRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpConfirmRequest").finish_non_exhaustive()
    }
}

impl Action for TotpConfirmRequest {
    const REQUIRED: &'static [&'static str] = &["code"];
    const OPTIONAL: &'static [&'static str] = &[];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        if let Err(error) = Code::parse(&self.code) {
            errors.push(FieldError::new(
                JsonPointer::root().key("code"),
                FieldErrorCode::InvalidValue,
                error.to_string(),
            ));
        }
        errors
    }
}

/// `POST /api/v1/auth/step-up`: the password again, and the second factor when the account has
/// one.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct StepUpRequest {
    /// The password of the account.
    pub password: String,
    /// The six digits of the authenticator app, or a recovery code (required when the account
    /// has a second factor).
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = "123456"))]
    pub code: Option<String>,
}

/// Shows no field: the password and the code are secrets.
impl fmt::Debug for StepUpRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StepUpRequest").finish_non_exhaustive()
    }
}

impl Action for StepUpRequest {
    const REQUIRED: &'static [&'static str] = &["password"];
    const OPTIONAL: &'static [&'static str] = &["code"];

    fn validate(&self) -> Vec<FieldError> {
        let mut errors = Vec::new();
        bounded(&self.password, MAX_PASSWORD_BYTES, "password", &mut errors);
        if let Some(code) = &self.code {
            code_field(code, "code", &mut errors);
        }
        errors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::{BodyError, parse_action};

    const TOKEN: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

    #[test]
    fn the_numbers_of_the_design() {
        assert_eq!(CHALLENGE_TTL_MS, 300_000);
        assert_eq!(STEP_UP_MS, 300_000);
        assert_eq!(MAX_CHALLENGE_FAILURES, 5);
        assert_eq!(MAX_CHALLENGES_PER_USER, 5);
        assert_eq!(MAX_CODE_BYTES, 64);
    }

    /// #305: a request printed with `{:?}` shows neither the password nor a code or challenge.
    #[test]
    fn the_debug_output_of_the_requests_shows_no_secret() {
        let login = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: "123456".to_owned(),
        };
        assert_eq!(format!("{login:?}"), "SecondFactorLoginRequest { .. }");
        let confirm = TotpConfirmRequest {
            code: "123456".to_owned(),
        };
        assert_eq!(format!("{confirm:?}"), "TotpConfirmRequest { .. }");
        let step_up = StepUpRequest {
            password: "a long passphrase".to_owned(),
            code: Some("123456".to_owned()),
        };
        assert_eq!(format!("{step_up:?}"), "StepUpRequest { .. }");
        // The parsed code is redacted by its own type.
        let factor = SecondFactor::parse("123456").unwrap();
        assert!(!format!("{factor:?}").contains("123456"));
    }

    #[test]
    fn a_proof_in_the_future_is_ahead_and_no_proof_never_counts() {
        // The login counts while there is no mark, the mark alone once there is one.
        assert!(!proof_is_ahead(100, None, 100));
        assert!(proof_is_ahead(101, None, 100));
        assert!(!proof_is_ahead(101, Some(100), 100));
        assert!(proof_is_ahead(100, Some(101), 100));
        // Withdrawn: never ahead, and never fresh, not even for a login a moment ago.
        for now in [i64::MIN + STEP_UP_MS, 0, 100, i64::MAX] {
            assert!(!proof_is_ahead(now, Some(NO_PROOF), now), "{now}");
            assert_eq!(fresh_until(now, Some(NO_PROOF), now), None, "{now}");
        }
    }

    #[test]
    fn the_numbers_of_the_failure_rule() {
        assert_eq!(FREE_FAILURES, 5);
        assert_eq!(FAILURE_WAIT_BASE_MS, 60_000);
        assert_eq!(FAILURE_WAIT_MAX_MS, 21_600_000);
        assert_eq!(LOCK_AFTER_FAILURES, 20);
        // Well inside the 100 consecutive failures of NIST SP 800-63B section 5.2.2.
        const { assert!(LOCK_AFTER_FAILURES <= 100) };
        // The free ones are what one challenge takes, and the lock comes after the waits are at
        // their longest.
        assert_eq!(FREE_FAILURES, MAX_CHALLENGE_FAILURES);
        const { assert!(FREE_FAILURES < LOCK_AFTER_FAILURES) };
    }

    const LAST: i64 = 1_000_000;
    const MINUTE: i64 = 60_000;
    const SIX_HOURS: i64 = 21_600_000;
    const YEAR: i64 = 365 * 24 * HOUR_MS;

    #[test]
    fn a_fresh_account_and_the_free_failures_are_open() {
        assert_eq!(standing(0, 0, LAST), Standing::Open);
        for failures in 0..=FREE_FAILURES {
            assert_eq!(standing(failures, LAST, LAST), Standing::Open, "{failures}");
        }
    }

    #[test]
    fn the_wait_doubles_from_a_minute_up_to_six_hours() {
        let waits: Vec<i64> = (FREE_FAILURES + 1..LOCK_AFTER_FAILURES)
            .map(|failures| match standing(failures, LAST, LAST) {
                Standing::Paused { wait_ms } => wait_ms,
                other => panic!("{failures}: {other:?}"),
            })
            .collect();
        assert_eq!(
            waits,
            [
                MINUTE,
                2 * MINUTE,
                4 * MINUTE,
                8 * MINUTE,
                16 * MINUTE,
                32 * MINUTE,
                64 * MINUTE,
                128 * MINUTE,
                256 * MINUTE,
                SIX_HOURS,
                SIX_HOURS,
                SIX_HOURS,
                SIX_HOURS,
                SIX_HOURS,
            ]
        );
    }

    #[test]
    fn a_wait_ends_to_the_millisecond() {
        let six = FREE_FAILURES + 1;
        assert_eq!(
            standing(six, LAST, LAST + 59_999),
            Standing::Paused { wait_ms: 1 }
        );
        assert_eq!(standing(six, LAST, LAST + 60_000), Standing::Open);
        assert_eq!(standing(six, LAST, LAST + 60_001), Standing::Open);
        // A clock that went back does not open the account, and the wait is never longer than the
        // one after a failure right now.
        for back in [1, 10, YEAR] {
            assert_eq!(
                standing(six, LAST, LAST - back),
                Standing::Paused { wait_ms: 60_000 },
                "{back}"
            );
        }
        // Time never forgives a failure: a year later the count is still there.
        assert_eq!(
            standing(LOCK_AFTER_FAILURES - 1, LAST, LAST + YEAR),
            Standing::Open
        );
        assert_eq!(
            standing(LOCK_AFTER_FAILURES, LAST, LAST + YEAR),
            Standing::Locked
        );
    }

    #[test]
    fn the_lock_has_no_end() {
        for failures in [LOCK_AFTER_FAILURES, LOCK_AFTER_FAILURES + 1, u32::MAX] {
            for now in [0, LAST, LAST + FAILURE_WAIT_MAX_MS, i64::MAX] {
                assert_eq!(standing(failures, LAST, now), Standing::Locked);
            }
        }
        assert_eq!(
            standing(LOCK_AFTER_FAILURES - 1, LAST, LAST),
            Standing::Paused {
                wait_ms: FAILURE_WAIT_MAX_MS
            }
        );
    }

    #[test]
    fn the_count_stops_at_the_lock() {
        assert_eq!(next_failures(0), 1);
        assert_eq!(next_failures(FREE_FAILURES), FREE_FAILURES + 1);
        assert_eq!(
            next_failures(LOCK_AFTER_FAILURES - 2),
            LOCK_AFTER_FAILURES - 1
        );
        assert_eq!(next_failures(LOCK_AFTER_FAILURES - 1), LOCK_AFTER_FAILURES);
        assert_eq!(next_failures(LOCK_AFTER_FAILURES), LOCK_AFTER_FAILURES);
        assert_eq!(next_failures(u32::MAX), LOCK_AFTER_FAILURES);
    }

    #[test]
    fn an_alert_goes_out_once_per_crossing() {
        let paused = Some(FailureAlert::Paused);
        let locked = Some(FailureAlert::Locked);
        assert_eq!(alert(0, 1), None);
        assert_eq!(alert(FREE_FAILURES - 1, FREE_FAILURES), None);
        assert_eq!(alert(FREE_FAILURES, FREE_FAILURES + 1), paused);
        assert_eq!(alert(FREE_FAILURES + 1, FREE_FAILURES + 2), None);
        assert_eq!(
            alert(LOCK_AFTER_FAILURES - 2, LOCK_AFTER_FAILURES - 1),
            None
        );
        assert_eq!(alert(LOCK_AFTER_FAILURES - 1, LOCK_AFTER_FAILURES), locked);
        // At the lock the count stays: no alert for the failures that follow.
        assert_eq!(alert(LOCK_AFTER_FAILURES, LOCK_AFTER_FAILURES), None);
        // A jump over both thresholds is the lock.
        assert_eq!(alert(0, LOCK_AFTER_FAILURES), locked);
        // No change is no alert.
        assert_eq!(alert(0, 0), None);
        assert_eq!(alert(FREE_FAILURES + 1, FREE_FAILURES + 1), None);
        // The sequence of the counts of a long attack: exactly two alerts.
        let mut count = 0;
        let mut alerts = Vec::new();
        for _ in 0..1_000 {
            let next = next_failures(count);
            alerts.extend(alert(count, next));
            count = next;
        }
        assert_eq!(alerts, [FailureAlert::Paused, FailureAlert::Locked]);
    }

    #[test]
    fn the_numbers_of_the_cap() {
        assert_eq!(CAP_WINDOW_MS, 86_400_000);
        assert_eq!(CAP_WRONG_CODES, 10);
        // The cap is reached before the lock of the consecutive count (20), so it binds an owner
        // who logs in in between; and it is more than the free failures of one cycle.
        let cap = u32::try_from(CAP_WRONG_CODES).unwrap();
        assert!(cap < LOCK_AFTER_FAILURES);
        assert!(cap > FREE_FAILURES);
    }

    /// The age, in milliseconds, of the oldest of ten wrong codes given a second apart.
    const NINE_SECONDS: i64 = 9_000;
    /// When the oldest of ten wrong codes was given, the newest being at `LAST`.
    const OLDEST: i64 = LAST - NINE_SECONDS;

    /// `n` wrong codes a second apart, the newest at `newest`.
    fn spread(n: usize, newest: i64) -> Vec<i64> {
        (0..n)
            .map(|index| {
                newest.saturating_sub(1_000_i64.saturating_mul(i64::try_from(index).unwrap()))
            })
            .collect()
    }

    fn window(count: usize, wait_ms: Option<i64>) -> Window {
        Window { count, wait_ms }
    }

    #[test]
    fn no_wrong_code_is_an_empty_window() {
        assert_eq!(in_window(&[], LAST), window(0, None));
        assert_eq!(in_window(&[], LAST), Window::default());
    }

    #[test]
    fn the_cap_is_reached_with_the_tenth_wrong_code_and_not_before() {
        assert_eq!(
            in_window(&spread(CAP_WRONG_CODES - 1, LAST), LAST),
            window(9, None)
        );
        // The tenth newest is the oldest of ten: 9 s before LAST, and it frees a day after it.
        let waits = Some(CAP_WINDOW_MS - NINE_SECONDS);
        assert_eq!(
            in_window(&spread(CAP_WRONG_CODES, LAST), LAST),
            window(10, waits)
        );
        // More than ten (never stored, but allowed as input) wait for the tenth newest.
        assert_eq!(in_window(&spread(12, LAST), LAST), window(12, waits));
        assert_eq!(in_window(&spread(1, LAST), LAST), window(1, None));
    }

    #[test]
    fn a_wrong_code_leaves_the_window_to_the_millisecond() {
        let ten = spread(CAP_WRONG_CODES, LAST);
        // One millisecond before the oldest leaves, 1 ms of wait is left and all ten count.
        assert_eq!(
            in_window(&ten, OLDEST + CAP_WINDOW_MS - 1),
            window(10, Some(1))
        );
        // At that millisecond it is forgotten: nine count, the cap is not reached.
        assert_eq!(in_window(&ten, OLDEST + CAP_WINDOW_MS), window(9, None));
        assert_eq!(in_window(&ten, OLDEST + CAP_WINDOW_MS + 1), window(9, None));
        // The newest leaves a day after it was given, and the last of the others a millisecond
        // before.
        assert_eq!(in_window(&ten, LAST + CAP_WINDOW_MS), window(0, None));
        assert_eq!(in_window(&ten, LAST + CAP_WINDOW_MS - 1), window(1, None));
    }

    #[test]
    fn the_order_of_the_times_does_not_matter() {
        let mut ten = spread(CAP_WRONG_CODES, LAST);
        let sorted = in_window(&ten, LAST);
        ten.reverse();
        assert_eq!(in_window(&ten, LAST), sorted);
        ten.swap(0, 5);
        ten.swap(2, 7);
        assert_eq!(in_window(&ten, LAST), sorted);
        assert_eq!(sorted.wait_ms, Some(CAP_WINDOW_MS - NINE_SECONDS));
    }

    #[test]
    fn old_wrong_codes_do_not_count_towards_the_cap() {
        // Five fresh ones and five of two days ago: the cap is not reached.
        let mut mixed = spread(5, LAST);
        mixed.extend(spread(5, LAST - 2 * CAP_WINDOW_MS));
        assert_eq!(in_window(&mixed, LAST), window(5, None));
    }

    #[test]
    fn a_clock_that_went_back_does_not_give_the_budget_back() {
        // Ten wrong codes in what is now the future: they all count, and the wait is a day and
        // not longer.
        for ahead in [MINUTE, 365 * CAP_WINDOW_MS] {
            assert_eq!(
                in_window(&spread(CAP_WRONG_CODES, LAST + ahead), LAST),
                window(10, Some(CAP_WINDOW_MS))
            );
        }
        // Only the newest five lie in the future: the oldest of the ten keeps its time.
        assert_eq!(
            in_window(&spread(CAP_WRONG_CODES, LAST + 4500), LAST),
            window(10, Some(CAP_WINDOW_MS + 4500 - NINE_SECONDS))
        );
        // The extremes saturate instead of overflowing.
        assert_eq!(
            in_window(&[i64::MAX; 10], i64::MIN),
            window(10, Some(CAP_WINDOW_MS))
        );
        assert_eq!(in_window(&[i64::MIN + 1], i64::MAX), window(0, None));
    }

    #[test]
    fn a_session_is_fresh_after_its_login_and_after_each_step_up() {
        let created = 1_000_000;
        // The login itself starts the window.
        assert_eq!(
            fresh_until(created, None, created),
            Some(created + STEP_UP_MS)
        );
        assert_eq!(
            fresh_until(created, None, created + STEP_UP_MS - 1),
            Some(created + STEP_UP_MS)
        );
        assert_eq!(fresh_until(created, None, created + STEP_UP_MS), None);
        // A step-up later restarts it.
        let stepped = created + 10 * STEP_UP_MS;
        assert_eq!(
            fresh_until(created, Some(stepped), stepped + 5),
            Some(stepped + STEP_UP_MS)
        );
        assert_eq!(
            fresh_until(created, Some(stepped), stepped + STEP_UP_MS),
            None
        );
        assert_eq!(fresh_until(created, Some(stepped), created + 1), None);
        // The clock was set back before the step-up (#305): the step-up is still the latest
        // proof, fresh from its own moment to the millisecond its window ends, and not beyond
        // it when the clock is put right again.
        let back = created - 3 * STEP_UP_MS;
        assert_eq!(
            fresh_until(created, Some(back), back),
            Some(step_up_expires_at(back))
        );
        assert_eq!(
            fresh_until(created, Some(back), back + STEP_UP_MS - 1),
            Some(step_up_expires_at(back))
        );
        assert_eq!(fresh_until(created, Some(back), back + STEP_UP_MS), None);
        assert_eq!(fresh_until(created, Some(back), created + 1), None);
        // A clock before the login is not fresh.
        assert_eq!(fresh_until(created, None, created - 1), None);
    }

    #[test]
    fn a_step_up_counts_for_five_minutes() {
        let at = 1_000_000;
        assert_eq!(step_up_expires_at(at), 1_300_000);
        assert!(!step_up_active(None, at));
        assert!(!step_up_active(None, 0));
        assert!(step_up_active(Some(at), at));
        assert!(step_up_active(Some(at), at + 1));
        assert!(step_up_active(Some(at), at + STEP_UP_MS - 1));
        assert!(!step_up_active(Some(at), at + STEP_UP_MS));
        assert!(!step_up_active(Some(at), at + STEP_UP_MS + 1));
        // A clock that went back past the step-up does not revive it.
        assert!(!step_up_active(Some(at), at - 1));
        assert!(!step_up_active(Some(at), i64::MIN));
        // Saturating at the end of time.
        assert_eq!(step_up_expires_at(i64::MAX), i64::MAX);
        assert!(!step_up_active(Some(i64::MAX), i64::MAX));
        assert!(step_up_active(Some(i64::MAX - 1), i64::MAX - 1));
    }

    #[test]
    fn the_two_kinds_of_code_are_told_apart() {
        assert_eq!(
            SecondFactor::parse("123456"),
            Ok(SecondFactor::Totp(Code::parse("123456").unwrap()))
        );
        assert_eq!(
            SecondFactor::parse("123 456"),
            Ok(SecondFactor::Totp(Code::parse("123456").unwrap()))
        );
        assert_eq!(
            SecondFactor::parse("aaaq-eaye-auda-ocaj"),
            Ok(SecondFactor::Recovery(
                RecoveryCode::parse("AAAQEAYEAUDAOCAJ").unwrap()
            ))
        );
        for refused in [
            "",
            "12345",
            "1234567",
            "AAAQ-EAYE",
            "not a code",
            "0000000000000000",
        ] {
            assert_eq!(
                SecondFactor::parse(refused),
                Err(SecondFactorError),
                "{refused:?}"
            );
        }
        assert_eq!(
            SecondFactorError.to_string(),
            "the code is neither six digits from the authenticator app nor a recovery code"
        );
    }

    fn pointers(errors: &[FieldError]) -> Vec<String> {
        errors
            .iter()
            .map(|error| error.pointer.to_string())
            .collect()
    }

    #[test]
    fn the_login_request_checks_the_challenge_and_the_code() {
        let ok: SecondFactorLoginRequest =
            parse_action(format!(r#"{{"challenge":"{TOKEN}","code":"123456"}}"#).as_bytes())
                .unwrap();
        assert_eq!(ok.code, "123456");
        let recovery = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: "AAAQ-EAYE-AUDA-OCAJ".to_owned(),
        };
        assert_eq!(recovery.validate(), vec![]);
        let bad = SecondFactorLoginRequest {
            challenge: "short".to_owned(),
            code: "12".to_owned(),
        };
        assert_eq!(pointers(&bad.validate()), ["/challenge", "/code"]);
        let long = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: "1".repeat(MAX_CODE_BYTES + 1),
        };
        let errors = long.validate();
        assert_eq!(pointers(&errors), ["/code"]);
        assert_eq!(errors[0].detail, "code must have at most 64 bytes");
        let at_the_limit = SecondFactorLoginRequest {
            challenge: TOKEN.to_owned(),
            code: " ".repeat(MAX_CODE_BYTES),
        };
        let errors = at_the_limit.validate();
        assert_eq!(
            errors[0].detail,
            "the code is neither six digits from the authenticator app nor a recovery code"
        );
        let Err(BodyError::Invalid(errors)) =
            parse_action::<SecondFactorLoginRequest>(br#"{"code":"123456"}"#)
        else {
            panic!("a missing challenge is refused");
        };
        assert_eq!(pointers(&errors), ["/challenge"]);
        assert!(
            parse_action::<SecondFactorLoginRequest>(br#"{"challenge":"x","code":"1","a":1}"#)
                .is_err()
        );
    }

    #[test]
    fn the_confirm_request_takes_only_a_totp_code() {
        let ok = TotpConfirmRequest {
            code: "123 456".to_owned(),
        };
        assert_eq!(ok.validate(), vec![]);
        // A recovery code does not confirm an authenticator.
        let recovery = TotpConfirmRequest {
            code: "AAAQ-EAYE-AUDA-OCAJ".to_owned(),
        };
        let errors = recovery.validate();
        assert_eq!(pointers(&errors), ["/code"]);
        assert_eq!(errors[0].detail, "a code is 6 digits");
        let parsed: TotpConfirmRequest = parse_action(br#"{"code":"123456"}"#).unwrap();
        assert_eq!(parsed.code, "123456");
        assert!(parse_action::<TotpConfirmRequest>(b"{}").is_err());
    }

    #[test]
    fn the_step_up_request_has_an_optional_code() {
        let without: StepUpRequest = parse_action(br#"{"password":"secret"}"#).unwrap();
        assert_eq!(without.code, None);
        assert_eq!(without.validate(), vec![]);
        let with: StepUpRequest =
            parse_action(br#"{"password":"secret","code":"123456"}"#).unwrap();
        assert_eq!(with.code.as_deref(), Some("123456"));
        let recovery = StepUpRequest {
            password: "secret".to_owned(),
            code: Some("aaaq-eaye-auda-ocaj".to_owned()),
        };
        assert_eq!(recovery.validate(), vec![]);
        let bad = StepUpRequest {
            password: String::new(),
            code: Some("nope".to_owned()),
        };
        assert_eq!(pointers(&bad.validate()), ["/password", "/code"]);
        let long = StepUpRequest {
            password: "x".repeat(MAX_PASSWORD_BYTES + 1),
            code: None,
        };
        assert_eq!(pointers(&long.validate()), ["/password"]);
        assert!(parse_action::<StepUpRequest>(br#"{"code":"123456"}"#).is_err());
    }

    #[test]
    fn a_pending_authenticator_waits_fifteen_minutes() {
        assert_eq!(PENDING_TOTP_TTL_MS, 900_000);
        // Longer than a sign-in challenge (a person scans a code), shorter than the step-up
        // a stolen session could be abused over for a whole afternoon.
        const { assert!(PENDING_TOTP_TTL_MS > CHALLENGE_TTL_MS) };
        const { assert!(PENDING_TOTP_TTL_MS <= HOUR_MS) };
        assert_eq!(pending_totp_expires_at(1_000), 901_000);
        assert_eq!(pending_totp_expires_at(i64::MAX), i64::MAX);
    }

    #[test]
    fn a_pending_authenticator_expires_to_the_millisecond() {
        let started = 1_000_000;
        assert!(!pending_totp_expired(started, started));
        assert!(!pending_totp_expired(
            started,
            started + PENDING_TOTP_TTL_MS - 1
        ));
        assert!(pending_totp_expired(started, started + PENDING_TOTP_TTL_MS));
        assert!(pending_totp_expired(
            started,
            started + PENDING_TOTP_TTL_MS + 1
        ));
        // A small correction of the clock does not end it; a start further ahead is no start (#43).
        assert!(!pending_totp_expired(started, started - 1));
        assert!(!pending_totp_expired(started, started - 60_000));
        assert!(pending_totp_expired(started, started - 60_001));
        assert!(pending_totp_expired(started, 0));
        // Saturating arithmetic: a start at the end of time never expires before it.
        assert!(!pending_totp_expired(i64::MAX, i64::MAX - 1));
    }
}
