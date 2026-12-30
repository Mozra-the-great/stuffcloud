//! The second factor of an account (A-05, SPEC 6, ADR 0020): TOTP enrolment, recovery codes,
//! the second step of a login and step-up re-authentication.
//!
//! All paths are below `/api/v1`:
//!
//! - `GET /account/second-factor` (`account:read`): the state of the authenticator, how many
//!   passkeys the account has (A-04, [`crate::passkey_api`]; each is a second factor too), how many
//!   recovery codes are left and the wrong codes in a row (`failed_attempts`, `last_failed_at`:
//!   what the owner needs to see an attack without a mailer). Never a secret.
//! - `POST /account/totp` (`account:write`, step-up): starts an enrolment and answers with the
//!   new secret and its `otpauth://` URI **once**; the secret is stored pending and never
//!   returned or logged again. The enrolment is bound to the session that started it and waits
//!   [`stuffcloud_core::second_factor::PENDING_TOTP_TTL_MS`] (15 minutes) for its first code.
//! - `POST /account/totp/confirm` (browser session): the first code of the new app activates
//!   it, answers with the ten recovery codes **once**, and ends the account's other sessions.
//!   Only the session that started the enrolment can confirm it, and only while it has not
//!   expired (409 otherwise). The confirming session gets new tokens (see below).
//! - `DELETE /account/totp` (`account:write`, step-up): switches the authenticator off; while the
//!   account has a passkey, the second step and the recovery codes stay; the
//!   session that did it gets new tokens (see below).
//! - `POST /account/recovery-codes` (`account:write`, step-up): a new set of ten; the old
//!   ones stop working.
//! - `POST /auth/login/second-factor` (public): the second step of a login, with the challenge
//!   the password step answered with (202) and a code or a recovery code.
//! - `POST /auth/step-up` (browser session): the password (and a code) again; the session
//!   counts as freshly authenticated for five minutes and gets new tokens (see below). Which
//!   routes need it is declared with the route (`Requirement::StepUp`, [`crate::server`]); the
//!   guard answers `step-up-required`.
//!
//! **The session is rotated when its privilege changes** (ADR 0020 addendum, #282): a step-up,
//! the confirmation of an authenticator and switching it off store new session and CSRF tokens
//! in the transaction that makes the change, so a copy of the old token never profits from it
//! (it is `401` from then on) and a copy that was taken before a step-up cannot ride on it. The
//! new cookies are set through `crate::auth::set_rotated_cookies`, the new CSRF token is in
//! the body. The account's other sessions behave as before: a step-up leaves them alone,
//! confirming ends them, switching off ends them when the authenticator was active.
//!
//! Every attempt at a code or a password is throttled like the password step of a login
//! ([`crate::throttle`]): by client address and by account, a wrong one is a failure. The second
//! step of a login shares the account's count with the password step. A step-up and the
//! confirmation of an authenticator come from a session of the account and are held back only
//! by the count of the account's sessions, never by the failed logins of strangers (#305, ADR
//! 0027). A challenge also ends after five wrong codes or passkeys (ADR 0041). Every wrong second
//! step gets the same answer, whatever the reason.
//!
//! **An answer of the server that is an error costs the person nothing** (#305): the code, the
//! challenge and the session of a login (the mark and the new tokens of a step-up) are one
//! transaction, everything else that can fail is done before it (except that the answer to a login
//! formats the times of its new session after it), and an attempt that ends in an error is
//! refunded in the throttles (`or_refund` in `accounts.rs`). It does not hold for a client that
//! hangs up, or runs into the time limit, while the transaction is written: that one ends
//! anyway, so the code may be used up and the session rotated or started without anybody having
//! seen the answer, and the attempt counts as a failure in the throttles (#331).
//!
//! **Wrong codes in a row** are also counted for good, per account (ADR 0020 addendum, #283):
//! only a holder of the password can raise the count (the second step needs a challenge, a
//! step-up the password), only a right code or recovery code resets it. After five the
//! authenticator app is paused for a wait that doubles from a minute to six hours (`429` with
//! `Retry-After`), after 20 it is locked (`403 second-factor-locked`); a recovery code is
//! never held back. Every wrong one is the unsampled audit event `login.second_factor_failed`
//! (`step_up.second_factor_failed`), the metric `second_factor_failed`, and, where the count
//! crosses the five or reaches the lock, a mail to the account's address when the mailer is set
//! up ([`crate::mail::FailureJob`]). A second step that was **not checked** because the app is
//! paused or locked is no guess, so it does not count against the account, but it counts as a
//! light failure for the client address (no refund): nobody can make the server open write
//! transactions at will with a valid challenge in hand ([`crate::throttle::Reservation::blocked`]).
//!
//! **While the secrets key is not usable** (#350) a code of the app is answered `503
//! second-factor-unavailable` and costs neither the account nor the address anything. So that nobody
//! can loop on that, an account gets six such looks at its secret and then the same answer without
//! one, for a second up to a minute ([`crate::throttle::UNOPENED_RULE`], #373). A recovery code is not held back.
//!
//! **A rolling cap** (ADR 0020 addendum, #289) bounds what the count in a row cannot: it is
//! reset by every right second factor, so an owner who logs in often would give a guesser who
//! holds the password a new budget with each login. Every wrong *code* of the authenticator app
//! (not a recovery code) is also written to a window of 24 hours that a right second factor does
//! not clear and a restart does not forget; at ten of them no code is checked until the oldest
//! is a day old: `429` with `Retry-After` and the detail "too many wrong codes in the last 24
//! hours" (the same problem type, the metric `second_factor_blocked` and the address failure as
//! for a pause). When a pause holds too, the answer is the one that ends later (#291). A recovery code is never held back, so it is the owner's way out; only the
//! holder of the password can raise the count (the second step needs a challenge, a step-up the
//! password), so it tells a stranger nothing.

use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::field::FieldErrorCode;
use stuffcloud_core::keyring::Unavailable;
use stuffcloud_core::recovery::{CODE_BYTES, COUNT, RecoveryCode, SALT_BYTES, set_from};
use stuffcloud_core::second_factor::{
    SecondFactor, SecondFactorLoginRequest, StepUpRequest, TotpConfirmRequest,
    pending_totp_expires_at, step_up_expires_at,
};
use stuffcloud_core::token::Token;
use stuffcloud_core::totp::{Code, Secret, provisioning_uri};
use stuffcloud_db::{
    Blocked, Confirmation, Disabling, Enrolment, Failure, RecoveryEntry, SecondFactorStatus,
    SecondStep, SecondStepMethods, Session, StepUpOutcome, TotpState, Used, User, recovery_entry,
    token_hash,
};
use utoipa::ToSchema;

use crate::access::{Attempt, audit_attempt};
use crate::accounts::{
    REASON_LOGIN_FAILED, audit_failed_login, caller, client_of, field, logged_in_response,
    or_refund, parse_body, stored_password, throttled, verify_reserved,
};
use crate::auth::{
    Authentication, IssuedTokens, new_session, note_rejection, session_ended, set_rotated_cookies,
};
use crate::mail::FailureJob;
use crate::passkeys::{is_usable, last_second_factor};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::rfc3339;
use crate::sessions::SessionState;
use crate::state::AppState;
use crate::throttle::{Reservation, account_key, id_key};

/// Route of the second-factor state below `/api/v1`.
pub const SECOND_FACTOR_PATH: &str = "/account/second-factor";
/// Route of the authenticator below `/api/v1`.
pub const TOTP_PATH: &str = "/account/totp";
/// Route of the confirmation of the authenticator below `/api/v1`.
pub const TOTP_CONFIRM_PATH: &str = "/account/totp/confirm";
/// Route of the recovery codes below `/api/v1`.
pub const RECOVERY_CODES_PATH: &str = "/account/recovery-codes";
/// Route of the second step of a login below `/api/v1`.
pub const LOGIN_SECOND_FACTOR_PATH: &str = "/auth/login/second-factor";
/// Route of the step-up below `/api/v1`.
pub const STEP_UP_PATH: &str = "/auth/step-up";

/// The detail of every failed second step of a login, whatever the reason (a wrong code, a used
/// or unknown challenge, an expired one).
pub const INVALID_SECOND_FACTOR: &str =
    "the code is wrong or the sign-in has expired; log in again if it keeps failing";

/// A code of the authenticator app, as the challenge lists it.
pub const METHOD_TOTP: &str = "totp";
/// A passkey, as the challenge lists it.
pub const METHOD_PASSKEY: &str = "passkey";
/// A recovery code, as the challenge lists it.
pub const METHOD_RECOVERY_CODE: &str = "recovery_code";

/// Metric label of a wrong second factor (a code or a recovery code, at a login or a step-up):
/// the signal "password right, code wrong", apart from `login_failed`.
pub const REASON_SECOND_FACTOR_FAILED: &str = "second_factor_failed";
/// Metric label of a code that was not checked because the authenticator app is paused or
/// locked after wrong codes in a row.
pub const REASON_SECOND_FACTOR_BLOCKED: &str = "second_factor_blocked";

/// The state of the authenticator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TotpStatus {
    /// None: logging in needs the password only, unless the account has a passkey.
    Off,
    /// A secret was issued and no code confirmed it: it changes nothing about logging in.
    Pending,
    /// Logging in needs a code of the app or a recovery code too.
    Active,
}

/// `GET /api/v1/account/second-factor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SecondFactorState {
    /// The state of the authenticator.
    pub totp: TotpStatus,
    /// When it was activated (RFC 3339, UTC); only when active.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_at: Option<String>,
    /// How many passkeys the account has: with one, logging in needs it, or the password and a
    /// second factor.
    /// Always sent; optional in the schema because it came later (a client reads a missing one as
    /// 0).
    #[schema(required = false)]
    pub passkeys: u64,
    /// How many recovery codes are unused.
    pub recovery_codes_remaining: u64,
    /// When the current set of recovery codes was made (RFC 3339, UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_codes_generated_at: Option<String>,
    /// Wrong codes in a row since the last right second factor: after 5 the authenticator app is paused, at 20 it is locked, and a recovery code is never held back.
    pub failed_attempts: u32,
    /// When the latest wrong code was given (RFC 3339, UTC); only while `failed_attempts` is above 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_failed_at: Option<String>,
    /// Whether the account needs a second factor, whether it has one or not (settings group `second-factor`,
    /// ADR 0077): without its last one it can only set up another.
    /// Always sent; optional in the schema because it came later (a client reads a missing one as `false`).
    #[schema(required = false)]
    pub required: bool,
    /// Until when the account has time to set one up, or would have if it lost the one it has (RFC 3339, UTC): then it is
    /// locked until an admin releases it (ADR 0080). A time that has passed when nothing is left. The time counts while the server
    /// runs, so the end can move to a later date. Absent when `required` is `false`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_up_until: Option<String>,
}

/// `POST /api/v1/account/totp`: the one time the secret is shown.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TotpEnrolment {
    /// The secret in base32 (20 random bytes), for apps that take it typed.
    #[schema(example = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ")]
    pub secret: String,
    /// The `otpauth://` URI of the secret (the content of the QR code).
    pub uri: String,
    /// Who the app lists the account under (the host of the app address).
    pub issuer: String,
    /// The HMAC algorithm the app must use.
    pub algorithm: String,
    /// Digits of a code.
    pub digits: usize,
    /// Seconds a code is valid.
    pub period: i64,
    /// When the enrolment runs out (RFC 3339, UTC): the first code must be confirmed before, by this session.
    pub expires_at: String,
}

/// Leaves the secret and the URI that contains it out.
impl fmt::Debug for TotpEnrolment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpEnrolment")
            .field("issuer", &self.issuer)
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// `POST /api/v1/account/recovery-codes`: the one time the codes are shown.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RecoveryCodes {
    /// Ten codes, each usable once, written `ABCD-EFGH-IJKL-MNOP`. Only their hashes are
    /// stored: nothing can show them again.
    pub codes: Vec<String>,
    /// When the set was made (RFC 3339, UTC).
    pub generated_at: String,
}

/// Leaves the codes out.
impl fmt::Debug for RecoveryCodes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoveryCodes")
            .field("generated_at", &self.generated_at)
            .finish_non_exhaustive()
    }
}

/// `POST /api/v1/account/totp/confirm`: the one time the recovery codes are shown, and the new
/// CSRF token of the session that confirmed (its tokens were rotated).
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct TotpConfirmed {
    /// Ten codes, each usable once, written `ABCD-EFGH-IJKL-MNOP`. Only their hashes are
    /// stored: nothing can show them again.
    pub codes: Vec<String>,
    /// When the set was made (RFC 3339, UTC).
    pub generated_at: String,
    /// Send this in the `X-CSRF-Token` header of every write from now on; the matching cookie
    /// is set by this answer. The CSRF token of the request no longer works.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub csrf_token: String,
}

/// Leaves the codes and the CSRF token out.
impl fmt::Debug for TotpConfirmed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpConfirmed")
            .field("generated_at", &self.generated_at)
            .finish_non_exhaustive()
    }
}

/// `DELETE /api/v1/account/totp`: the new CSRF token of the session that switched the
/// authenticator off (its tokens were rotated).
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RotatedSession {
    /// Send this in the `X-CSRF-Token` header of every write from now on; the matching cookie
    /// is set by this answer. The CSRF token of the request no longer works.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub csrf_token: String,
}

/// Leaves the CSRF token out.
impl fmt::Debug for RotatedSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RotatedSession").finish_non_exhaustive()
    }
}

/// `POST /api/v1/auth/login` for an account with a second factor (202): the password was right,
/// the login is not complete.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SecondFactorChallenge {
    /// Always `true`: tells this answer from a started session.
    pub second_factor_required: bool,
    /// Send it with the code to `POST /api/v1/auth/login/second-factor`.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub challenge: String,
    /// When the challenge ends (RFC 3339, UTC).
    pub expires_at: String,
    /// What the person may give, as far as the account has it: `totp` (six digits), `passkey` (start with `POST /api/v1/auth/passkey/options` and the challenge) or `recovery_code`.
    pub methods: Vec<String>,
}

/// Leaves the challenge out.
impl fmt::Debug for SecondFactorChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecondFactorChallenge")
            .field("second_factor_required", &self.second_factor_required)
            .field("expires_at", &self.expires_at)
            .field("methods", &self.methods)
            .finish_non_exhaustive()
    }
}

/// `POST /api/v1/auth/step-up`.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct StepUpState {
    /// Until when the session counts as freshly authenticated (RFC 3339, UTC).
    pub expires_at: String,
    /// Send this in the `X-CSRF-Token` header of every write from now on; the matching cookie
    /// is set by this answer. The session was given new tokens, so the CSRF token of the
    /// request no longer works.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub csrf_token: String,
    /// How many recovery codes are left; only when the step-up used one (`GET /api/v1/account/second-factor` always says it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_codes_remaining: Option<u64>,
}

/// Leaves the CSRF token out.
impl fmt::Debug for StepUpState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StepUpState")
            .field("expires_at", &self.expires_at)
            .field("recovery_codes_remaining", &self.recovery_codes_remaining)
            .finish_non_exhaustive()
    }
}

/// Fresh random bytes.
pub(crate) fn random<const N: usize>() -> Result<[u8; N], Problem> {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).map_err(|error| Problem::internal(&error))?;
    Ok(bytes)
}

/// A new set of recovery codes and what is stored for them: each with a fresh random salt.
pub(crate) fn new_recovery_set() -> Result<(Vec<RecoveryCode>, Vec<RecoveryEntry>), Problem> {
    let mut random_codes = [[0_u8; CODE_BYTES]; COUNT];
    for code in &mut random_codes {
        *code = random::<CODE_BYTES>()?;
    }
    let codes = set_from(&random_codes);
    let entries = codes
        .iter()
        .map(|code| Ok(recovery_entry(code, random::<SALT_BYTES>()?)))
        .collect::<Result<Vec<_>, Problem>>()?;
    Ok((codes, entries))
}

/// The recovery codes as they are shown.
pub(crate) fn show_codes(
    codes: &[RecoveryCode],
    generated_at: i64,
) -> Result<RecoveryCodes, Problem> {
    Ok(RecoveryCodes {
        codes: codes.iter().map(RecoveryCode::to_text).collect(),
        generated_at: rfc3339(generated_at)?,
    })
}

/// The account of the caller and its session (none for a token).
pub(crate) fn identity(parts: &Parts) -> Result<(User, Option<Session>), Problem> {
    let authentication = caller(parts)?;
    let user = authentication
        .user()
        .cloned()
        .ok_or_else(|| Problem::internal(&"an authenticated caller without an account"))?;
    Ok((user, authentication.session().cloned()))
}

/// The account and the session of a caller that must be a browser session: the routes that
/// rotate it are declared so (`session` or step-up, never a token), and the guard has refused
/// a token before the handler runs.
pub(crate) fn browser_identity(parts: &Parts) -> Result<(User, Session), Problem> {
    match identity(parts)? {
        (user, Some(session)) => Ok((user, session)),
        (_user, None) => Err(Problem::with_detail(
            ProblemKind::Forbidden,
            "this needs a browser session, not an API token",
        )),
    }
}

/// Notes that a TOTP secret could not be opened, for the limit of such codes of the account and in the
/// log.
fn note_unopened(state: &AppState, user_id: i64, reason: Unavailable, now: i64) {
    state.accounts().throttles().unopened(user_id, now);
    log_unavailable(state, reason);
}

/// Says in the log, at most once a minute, that a TOTP secret could not be opened or encrypted.
fn log_unavailable(state: &AppState, reason: Unavailable) {
    if let Some(suppressed) = state.totp_secret_log().admit() {
        tracing::error!(
            target: "stuffcloud::secrets",
            %reason,
            suppressed,
            "a TOTP secret cannot be encrypted or opened: check the secrets key (`stuffcloud-app secrets status`)"
        );
    }
}

/// Goes on with an attempt whose second factor is `factor`, unless it is a code of the
/// authenticator app and the last ones of the account could not be checked for want of a key
/// ([`crate::throttle::UNOPENED_RULE`]): then it is the same answer again, without a write
/// transaction, and costs as little as that one.
fn unless_unopened<'a>(
    state: &AppState,
    reservation: Reservation<'a>,
    user_id: i64,
    factor: Option<&SecondFactor>,
    method: &str,
) -> Result<Reservation<'a>, Problem> {
    if !matches!(factor, Some(SecondFactor::Totp(_))) {
        return Ok(reservation);
    }
    let now = state.now_millis();
    let throttles = state.accounts().throttles();
    let Some(wait) = throttles.unopened_wait(user_id, now) else {
        return Ok(reservation);
    };
    reservation.refund();
    note_rejection(state, REASON_SECOND_FACTOR_BLOCKED, method);
    Err(Problem::second_factor_unavailable().retry_in(wait))
}

/// The answer to a second factor that was not checked: the authenticator app is paused (429
/// with `Retry-After`, after wrong codes in a row or at the cap of 24 hours) or locked (403), or its
/// secret does not open (503, #350). No guess was made, so the account's count is not raised.
/// Counted as `second_factor_blocked`.
fn blocked_problem(
    state: &AppState,
    reservation: Reservation<'_>,
    user_id: i64,
    blocked: Blocked,
    now: i64,
    method: &str,
) -> Problem {
    if let Blocked::Unavailable(reason) = blocked {
        // The fault of the server, as any other of its errors: everybody behind the address may
        // meet it, and their recovery codes must still get through. What it costs is limited per
        // account instead.
        reservation.refund();
        note_unopened(state, user_id, reason, now);
    } else {
        // The attempt still cost a write transaction, so the address pays a failure.
        reservation.blocked(now);
    }
    note_rejection(state, REASON_SECOND_FACTOR_BLOCKED, method);
    match blocked {
        Blocked::Paused { wait_ms } => Problem::second_factor_paused(wait_ms),
        Blocked::Capped { wait_ms } => Problem::second_factor_capped(wait_ms),
        Blocked::Locked => Problem::second_factor_locked(),
        Blocked::Unavailable(_) => Problem::second_factor_unavailable(),
    }
}

/// A wrong second factor was counted: counts it in the metrics and, when the count crossed a
/// threshold, tells the owner by mail. The mail is a courtesy: without a mailer, with a full
/// queue or for an account without an address nothing happens, and the answer never waits for it.
fn note_failure(state: &AppState, user_id: i64, failure: Failure, method: &str) {
    note_rejection(state, REASON_SECOND_FACTOR_FAILED, method);
    if let Some(alert) = failure.alert {
        let _queued = state.mailer().submit_failure(FailureJob { user_id, alert });
    }
}

/// A count of recovery codes as the answers carry it.
fn shown_count(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// How many recovery codes an answer says are left: only when `used` is one of them.
fn codes_left(used: Used) -> Option<u64> {
    used.recovery_codes_remaining().map(shown_count)
}

pub(crate) fn describe_state(status: SecondFactorStatus) -> Result<SecondFactorState, Problem> {
    Ok(SecondFactorState {
        totp: match status.totp {
            TotpState::Off => TotpStatus::Off,
            TotpState::Pending => TotpStatus::Pending,
            TotpState::Active => TotpStatus::Active,
        },
        enabled_at: status.enabled_at.map(rfc3339).transpose()?,
        passkeys: shown_count(status.passkeys),
        recovery_codes_remaining: shown_count(status.recovery_codes_remaining),
        recovery_codes_generated_at: status
            .recovery_codes_generated_at
            .map(rfc3339)
            .transpose()?,
        failed_attempts: status.failed_attempts,
        last_failed_at: status.last_failed_at.map(rfc3339).transpose()?,
        required: status.required,
        set_up_until: status.set_up_until.map(rfc3339).transpose()?,
    })
}

async fn state_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, _session) = identity(&parts)?;
    let user_id = user.id;
    let now = state.now_millis();
    let status = state
        .db(move |db| db.second_factor_status(user_id, now))
        .await?;
    Ok(Json(describe_state(status)?).into_response())
}

/// `GET /api/v1/account/second-factor`.
#[utoipa::path(
    get,
    path = "/api/v1/account/second-factor",
    tag = "account",
    operation_id = "getSecondFactor",
    responses(
        (status = 200, description = "The state of the authenticator, the recovery codes and the wrong second factors in a row (never a secret or a code); a pending authenticator that ran out counts as none", body = SecondFactorState),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_second_factor(State(state): State<AppState>, request: Request<Body>) -> Response {
    state_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn begin_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let user_id = user.id;
    let session_id = session.id;
    let secret = Secret::from_bytes(random()?);
    let issuer = state.auth().app_origin.host().to_owned();
    let now = state.now_millis();
    let throttles = state.accounts().throttles();
    // Counted before the work starts, whatever comes of it: requests that arrive at once must not
    // pass together (#395).
    if let Some(wait) = throttles.enrolment_attempt(user_id, now) {
        // With a broken key it is the answer that the try would get.
        return Err(if state.vault().problem().is_some() {
            Problem::enrolment_unavailable().retry_in(wait)
        } else {
            throttled(state, wait, parts.method.as_str())
        });
    }
    let expires_at = rfc3339(pending_totp_expires_at(now))?;
    let stored = secret.clone();
    match state
        .db_as(&Authentication::of(&parts), move |db| {
            db.begin_totp(user_id, &stored, Some(session_id), now)
        })
        .await?
    {
        // Whatever the codes of an app before it met, this secret opens.
        Enrolment::Started => throttles.forget_unopened(user_id),
        Enrolment::AlreadyActive => {
            return Err(Problem::with_detail(
                ProblemKind::Conflict,
                "the account has an authenticator already; remove it with DELETE /api/v1/account/totp first",
            ));
        }
        Enrolment::Unavailable(reason) => {
            log_unavailable(state, reason);
            return Err(Problem::enrolment_unavailable());
        }
    }
    let uri = provisioning_uri(&issuer, &user.login, &secret);
    Ok((
        StatusCode::CREATED,
        Json(TotpEnrolment {
            secret: secret.to_base32(),
            uri,
            issuer,
            algorithm: "SHA1".to_owned(),
            digits: stuffcloud_core::totp::DIGITS,
            period: stuffcloud_core::totp::PERIOD_SECS,
            expires_at,
        }),
    )
        .into_response())
}

/// `POST /api/v1/account/totp`.
#[utoipa::path(
    post,
    path = "/api/v1/account/totp",
    tag = "account",
    operation_id = "beginTotp",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 201, description = "A new secret is stored as pending and shown now, once; confirm it with a code from the app, from this session, before `expires_at` (15 minutes; an earlier pending secret is replaced)", body = TotpEnrolment),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account has an active authenticator; remove it first. Or it logs in through the sign-in provider only (provider-only)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "The account started too many enrolments; see Retry-After, at most a minute", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next start is accepted"))),
        (status = 503, description = "The server cannot encrypt the secret, because its secrets key is not usable (second-factor-unavailable); nothing was stored. After six starts in a row the next ones of the same account get this answer without another look, until Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn begin_totp(State(state): State<AppState>, request: Request<Body>) -> Response {
    begin_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn confirm_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let user_id = user.id;
    let form: TotpConfirmRequest = parse_body(&parts, body).await?;
    let code = Code::parse(&form.code).map_err(|error| Problem::internal(&error))?;
    let client = client_of(state, &parts);
    let method = parts.method.as_str();
    let now = state.now_millis();
    // Everything the answer shows is made before the authenticator is activated: an error after
    // that would leave an account whose recovery codes nobody has seen.
    let (codes, entries) = new_recovery_set()?;
    let shown = show_codes(&codes, now)?;
    let tokens = IssuedTokens::generate()?;
    let rotation = tokens.rotation();
    let session_id = session.id;
    let attempt = state
        .accounts()
        .throttles()
        .reserve_in_session(client.bucket, user_id, now)
        .map_err(|wait| throttled(state, wait, method))?
        .unchecked();
    // A hang-up up to here gives the place back; the code is checked inside the transaction, so
    // from its start on one counts (#354). The transaction looks the session up again (#342).
    let caller = Authentication::of(&parts);
    state.still_admits(&caller).await?;
    let factor = SecondFactor::Totp(code);
    let reservation = unless_unopened(state, attempt.checking(), user_id, Some(&factor), method)?;
    let confirmed = state
        .db_as(&caller, move |db| {
            db.confirm_totp(
                user_id,
                &code,
                &entries,
                Some(session_id),
                Some(&rotation),
                now,
            )
        })
        .await;
    let (reservation, confirmation) = or_refund(reservation, confirmed)?;
    match confirmation {
        Confirmation::Confirmed { .. } => {
            reservation.refund();
            let mut response = Json(TotpConfirmed {
                codes: shown.codes,
                generated_at: shown.generated_at,
                csrf_token: tokens.csrf.to_hex(),
            })
            .into_response();
            set_rotated_cookies(state, &mut response, &session, &tokens);
            Ok(response)
        }
        Confirmation::NoSession => {
            reservation.refund();
            Err(session_ended())
        }
        Confirmation::NothingPending => {
            reservation.refund();
            Err(Problem::with_detail(
                ProblemKind::Conflict,
                "no authenticator is waiting for a code; start one with POST /api/v1/account/totp",
            ))
        }
        Confirmation::Expired => {
            reservation.refund();
            Err(Problem::with_detail(
                ProblemKind::Conflict,
                "the authenticator waited too long for its first code; start a new one with POST /api/v1/account/totp",
            ))
        }
        Confirmation::OtherSession => {
            reservation.refund();
            Err(Problem::with_detail(
                ProblemKind::Conflict,
                "the authenticator was started in another session; confirm it there, or start a new one in this session with POST /api/v1/account/totp",
            ))
        }
        Confirmation::Unavailable(reason) => {
            reservation.refund();
            note_unopened(state, user_id, reason, now);
            Err(Problem::second_factor_unavailable())
        }
        Confirmation::WrongCode => {
            reservation.failed(now);
            note_rejection(state, REASON_LOGIN_FAILED, method);
            Err(field(
                "code",
                FieldErrorCode::InvalidValue,
                "the code is wrong or outside the time window; check the clock of the phone",
            ))
        }
    }
}

/// `POST /api/v1/account/totp/confirm`.
#[utoipa::path(
    post,
    path = "/api/v1/account/totp/confirm",
    tag = "account",
    operation_id = "confirmTotp",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = TotpConfirmRequest, description = "The six digits the new authenticator app shows"),
    responses(
        (status = 200, description = "The authenticator is active. The ten recovery codes are shown now, once; every other session of the account has ended, and this session got new tokens (both cookies are set, the new CSRF token is in the body; the old session token and CSRF token are dead)", body = TotpConfirmed),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "No authenticator is waiting for a code, it waited longer than 15 minutes, or another session started it", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: not six digits, a wrong code", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The server cannot open the secret of the authenticator app, because its secrets key is missing or another one (second-factor-unavailable): the code was not checked, nothing was counted. From the sixth such answer in a row on, the next ones to the same account come without another look, until Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many wrong codes; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn confirm_totp(State(state): State<AppState>, request: Request<Body>) -> Response {
    confirm_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn disable_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let user_id = user.id;
    let now = state.now_millis();
    let tokens = IssuedTokens::generate()?;
    let rotation = tokens.rotation();
    let session_id = session.id;
    let rp_id = state.passkeys().rp_id().map(str::to_owned);
    let outcome = state
        .db_as(&Authentication::of(&parts), move |db| {
            db.disable_totp(
                user_id,
                &|passkey| is_usable(passkey, rp_id.as_deref()),
                Some(session_id),
                Some(&rotation),
                now,
            )
        })
        .await?;
    match outcome {
        Disabling::Disabled => {
            let mut response = Json(RotatedSession {
                csrf_token: tokens.csrf.to_hex(),
            })
            .into_response();
            set_rotated_cookies(state, &mut response, &session, &tokens);
            Ok(response)
        }
        Disabling::NothingToDisable => Err(Problem::with_detail(
            ProblemKind::NotFound,
            "the account has no authenticator",
        )),
        Disabling::LastSecondFactor => Err(last_second_factor()),
        Disabling::NoSession => Err(session_ended()),
    }
}

/// `DELETE /api/v1/account/totp`.
#[utoipa::path(
    delete,
    path = "/api/v1/account/totp",
    tag = "account",
    operation_id = "disableTotp",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "The authenticator and, without a passkey, the recovery codes are removed; every other session of the account has ended when it was active, and this session got new tokens (both cookies are set, the new CSRF token is in the body; the old session token and CSRF token are dead)", body = RotatedSession),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The account has no authenticator", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It is the last factor that can pass a second step that stays on (last-second-factor)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn disable_totp(State(state): State<AppState>, request: Request<Body>) -> Response {
    disable_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn regenerate_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, _session) = identity(&parts)?;
    let user_id = user.id;
    let (codes, entries) = new_recovery_set()?;
    let now = state.now_millis();
    let shown = show_codes(&codes, now)?;
    let replaced = state
        .db_as(&Authentication::of(&parts), move |db| {
            db.regenerate_recovery_codes(user_id, &entries, now)
        })
        .await?;
    if replaced {
        Ok(Json(shown).into_response())
    } else {
        Err(Problem::with_detail(
            ProblemKind::Conflict,
            "the account has no active authenticator and no passkey, so there is nothing to recover",
        ))
    }
}

/// `POST /api/v1/account/recovery-codes`.
#[utoipa::path(
    post,
    path = "/api/v1/account/recovery-codes",
    tag = "account",
    operation_id = "regenerateRecoveryCodes",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Ten new codes, shown now, once; every earlier code stopped working", body = RecoveryCodes),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account has no active authenticator and no passkey", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn regenerate_recovery_codes(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    regenerate_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The answer of the password step for an account with a second factor: the challenge `token`
/// (opened by the database until `expires_at`) instead of a session. It lists what the account can
/// answer it with; a recovery code always is one of them.
///
/// # Errors
///
/// An internal problem when the expiry is out of range.
pub fn challenge_response(
    token: &Token,
    expires_at: i64,
    methods: SecondStepMethods,
) -> Result<Response, Problem> {
    let methods = [
        (METHOD_TOTP, methods.totp),
        (METHOD_PASSKEY, methods.passkey),
        (METHOD_RECOVERY_CODE, true),
    ];
    let body = SecondFactorChallenge {
        second_factor_required: true,
        challenge: token.to_hex(),
        expires_at: rfc3339(expires_at)?,
        methods: methods
            .into_iter()
            .filter(|(_name, offered)| *offered)
            .map(|(name, _offered)| name.to_owned())
            .collect(),
    };
    Ok((StatusCode::ACCEPTED, Json(body)).into_response())
}

/// The refusal of a second step.
fn invalid_second_factor() -> Problem {
    Problem::with_detail(ProblemKind::InvalidCredentials, INVALID_SECOND_FACTOR)
}

async fn login_second_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: SecondFactorLoginRequest = parse_body(&parts, body).await?;
    let method = parts.method.as_str();
    let client = client_of(state, &parts);
    let now = state.now_millis();
    let challenge = Token::parse(form.challenge.as_bytes())
        .map(|token| token_hash(&token))
        .map_err(|error| Problem::internal(&error))?;
    let factor = SecondFactor::parse(&form.code).map_err(|error| Problem::internal(&error))?;
    let reservation = state
        .accounts()
        .throttles()
        .reserve_client(client.bucket, now)
        .map_err(|wait| throttled(state, wait, method))?
        .with_exemptions(client.exemptions);
    let owner = state
        .db(move |db| db.challenge_owner(&challenge, now))
        .await;
    let (mut reservation, owner) = or_refund(reservation, owner)?;
    let Some(user_id) = owner else {
        reservation.failed(now);
        note_rejection(state, REASON_LOGIN_FAILED, method);
        return Err(invalid_second_factor());
    };
    // The account's count is the one of the password step: guessing codes costs the same.
    if let Err(wait) = reservation.add_account(id_key(user_id), now) {
        reservation.refund();
        return Err(throttled(state, wait, method));
    }
    let reservation = unless_unopened(state, reservation, user_id, Some(&factor), method)?;
    // What the login needs besides its transaction is read and made before it, so that nothing
    // is left to fail once the code is used up (#305).
    let profile = state.db(move |db| db.profile(user_id)).await;
    let (reservation, profile) = or_refund(reservation, profile)?;
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let new = new_session(state, &parts, user_id, &tokens);
    let timeouts = state.auth().timeouts;
    let outcome = state
        .db(move |db| db.complete_second_step(&challenge, &factor, &new, &timeouts, now))
        .await;
    let (mut reservation, outcome) = or_refund(reservation, outcome)?;
    match outcome {
        SecondStep::LoggedIn { session, used } => {
            // The login is complete: the address becomes known for every name the person may
            // type in the password step (the login name and the e-mail address) and for the
            // account itself, as after a login without a second factor.
            if let Some(profile) = profile {
                for typed in std::iter::once(&profile.user.login).chain(profile.email.as_ref()) {
                    reservation.remember(account_key(typed));
                }
            }
            reservation.succeeded(now);
            logged_in_response(state, StatusCode::OK, &session, &tokens, codes_left(used))
        }
        SecondStep::Rejected(failure) => {
            // Counted by the database (and audited there, unsampled) in the transaction that
            // checked the code: "password right, code wrong".
            reservation.failed(now);
            note_failure(state, user_id, failure, method);
            Err(invalid_second_factor())
        }
        SecondStep::Blocked(blocked) => Err(blocked_problem(
            state,
            reservation,
            user_id,
            blocked,
            now,
            method,
        )),
        // The challenge ended since it was looked up (used up, expired, or a change of the
        // password took it along, #307).
        SecondStep::Unknown => {
            reservation.failed(now);
            note_rejection(state, REASON_LOGIN_FAILED, method);
            audit_failed_login(state, user_id);
            Err(invalid_second_factor())
        }
    }
}

/// `POST /api/v1/auth/login/second-factor`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/login/second-factor",
    tag = "auth",
    operation_id = "loginSecondFactor",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = SecondFactorLoginRequest, description = "The challenge of the password step, and a code of the authenticator app or a recovery code"),
    responses(
        (status = 200, description = "Logged in: the new session and its CSRF token (sets both cookies; the previous session of the browser has ended). `recovery_codes_remaining` says how many recovery codes are left when one was used", body = SessionState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The code is wrong, or the challenge is unknown, used up (five wrong codes or passkeys) or expired: the same answer for all of them", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed, or the authenticator app is locked after 20 wrong codes in a row (second-factor-locked): a recovery code works, and so does the operator's reset", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the challenge is not a token, the code is neither six digits nor a recovery code", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The server cannot open the secret of the authenticator app, because its secrets key is missing or another one (second-factor-unavailable): the code was not checked, nothing was counted; a recovery code works. From the sixth such answer in a row on, the next ones to the same account come without another look, until Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts, the authenticator app is paused after wrong codes in a row, or ten wrong codes were given in the last 24 hours (a recovery code still works in both cases); see Retry-After, which is the longer wait when both hold", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn login_second_factor(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    login_second_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The answer of a step-up to a password that is not the account's.
fn wrong_password() -> Problem {
    field(
        "password",
        FieldErrorCode::InvalidValue,
        "the password is wrong",
    )
}

async fn step_up_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (_user, session) = browser_identity(&parts)?;
    let form: StepUpRequest = parse_body(&parts, body).await?;
    let factor = form
        .code
        .as_deref()
        .map(SecondFactor::parse)
        .transpose()
        .map_err(|error| Problem::internal(&error))?;
    let client = client_of(state, &parts);
    let method = parts.method.as_str();
    let user_id = session.user.id;
    let attempt = state
        .accounts()
        .throttles()
        .reserve_in_session(client.bucket, user_id, state.now_millis())
        .map_err(|wait| throttled(state, wait, method))?
        .unchecked();
    // Until the password is checked, whatever ends the request gives the place back (#354).
    let caller = Authentication::of(&parts);
    state.still_admits(&caller).await?;
    let stored = stored_password(state, user_id).await?;
    let (reservation, verdict) = verify_reserved(
        state,
        attempt.checking(),
        &form.password,
        stored.as_deref(),
        method,
    )
    .await?;
    if !verdict.matches {
        reservation.failed(state.now_millis());
        note_rejection(state, REASON_LOGIN_FAILED, method);
        audit_attempt(state, user_id, Attempt::StepUpPassword).await;
        return Err(wrong_password());
    }
    let reservation = unless_unopened(state, reservation, user_id, factor.as_ref(), method)?;
    let now = state.now_millis();
    let session_id = session.id;
    // Nothing may fail once the rotation is committed: the person would be logged out with the
    // code spent. The step-up counts from `now`, whatever the clock said at the login (#305).
    let (reservation, expires_at) = or_refund(reservation, rfc3339(step_up_expires_at(now)))?;
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let rotation = tokens.rotation();
    let outcome = state
        .db_as(&caller, move |db| {
            db.step_up(
                session_id,
                user_id,
                stored.as_deref(),
                factor.as_ref(),
                Some(&rotation),
                now,
            )
        })
        .await;
    let (reservation, outcome) = or_refund(reservation, outcome)?;
    match outcome {
        StepUpOutcome::Granted { used } => {
            reservation.succeeded(now);
            let mut response = Json(StepUpState {
                expires_at,
                csrf_token: tokens.csrf.to_hex(),
                recovery_codes_remaining: used.and_then(codes_left),
            })
            .into_response();
            set_rotated_cookies(state, &mut response, &session, &tokens);
            Ok(response)
        }
        StepUpOutcome::SecondFactorRequired => {
            // The password was right; asking for the code is no guess.
            reservation.refund();
            Err(field(
                "code",
                FieldErrorCode::MissingField,
                "the account has a second factor: give a code of the authenticator app or a recovery code",
            ))
        }
        StepUpOutcome::Rejected(failure) => {
            reservation.failed(now);
            note_failure(state, user_id, failure, method);
            Err(field(
                "code",
                FieldErrorCode::InvalidValue,
                "the code is wrong, used before or outside the time window",
            ))
        }
        StepUpOutcome::Blocked(blocked) => {
            let problem = blocked_problem(state, reservation, user_id, blocked, now, method);
            Err(problem)
        }
        // A change from this session committed while the password was checked: the password given
        // is no longer the account's (#327).
        StepUpOutcome::PasswordChanged => {
            reservation.failed(now);
            note_rejection(state, REASON_LOGIN_FAILED, method);
            audit_attempt(state, user_id, Attempt::StepUpPassword).await;
            Err(wrong_password())
        }
        StepUpOutcome::NoSession => {
            reservation.refund();
            Err(session_ended())
        }
    }
}

/// `POST /api/v1/auth/step-up`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/step-up",
    tag = "auth",
    operation_id = "stepUp",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = StepUpRequest, description = "The password again, and a code of the authenticator app or a recovery code when the account has a second factor"),
    responses(
        (status = 200, description = "The session counts as freshly authenticated until `expires_at`, and it got new tokens (both cookies are set, the new CSRF token is in the body; the old session token and CSRF token are dead). `recovery_codes_remaining` says how many recovery codes are left when one was used", body = StepUpState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), the Origin or CSRF check failed, or the authenticator app is locked after 20 wrong codes in a row (second-factor-locked): a recovery code works", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: a wrong password, a missing or wrong code", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The server cannot open the secret of the authenticator app, because its secrets key is missing or another one (second-factor-unavailable): the code was not checked, nothing was counted; a recovery code works. From the sixth such answer in a row on, the next ones to the same account come without another look, until Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many wrong attempts, the authenticator app is paused after wrong codes in a row, or ten wrong codes were given in the last 24 hours (a recovery code still works in both cases); see Retry-After, which is the longer wait when both hold", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn step_up(State(state): State<AppState>, request: Request<Body>) -> Response {
    step_up_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::body::to_bytes;
    use stuffcloud_core::session::{Role, UserKind};
    use stuffcloud_core::totp::{code_at, step_at};

    use crate::auth::{Authentication, new_token};

    const PASSWORD: &str = "a long enough passphrase";

    /// #305: what `{:?}` prints of the answers that carry a secret, one by one.
    #[test]
    fn the_debug_output_of_the_answers_shows_no_secret() {
        let secret = "A".repeat(32);
        let at = "2025-11-19T00:00:00Z";
        let enrolment = TotpEnrolment {
            secret: secret.clone(),
            uri: format!("otpauth://totp/x?secret={secret}"),
            issuer: "app.example.com".to_owned(),
            algorithm: "SHA1".to_owned(),
            digits: 6,
            period: 30,
            expires_at: at.to_owned(),
        };
        assert_eq!(
            format!("{enrolment:?}"),
            format!(
                "TotpEnrolment {{ issuer: \"app.example.com\", algorithm: \"SHA1\", digits: 6, period: 30, expires_at: {at:?}, .. }}"
            )
        );
        let codes = vec!["AAAA-BBBB-CCCC-DDDD".to_owned()];
        let shown = RecoveryCodes {
            codes: codes.clone(),
            generated_at: at.to_owned(),
        };
        assert_eq!(
            format!("{shown:?}"),
            format!("RecoveryCodes {{ generated_at: {at:?}, .. }}")
        );
        let confirmed = TotpConfirmed {
            codes,
            generated_at: at.to_owned(),
            csrf_token: "5".repeat(64),
        };
        assert_eq!(
            format!("{confirmed:?}"),
            format!("TotpConfirmed {{ generated_at: {at:?}, .. }}")
        );
        let rotated = RotatedSession {
            csrf_token: "5".repeat(64),
        };
        assert_eq!(format!("{rotated:?}"), "RotatedSession { .. }");
        let challenge = SecondFactorChallenge {
            second_factor_required: true,
            challenge: "5".repeat(64),
            expires_at: at.to_owned(),
            methods: vec!["totp".to_owned()],
        };
        assert_eq!(
            format!("{challenge:?}"),
            format!(
                "SecondFactorChallenge {{ second_factor_required: true, expires_at: {at:?}, methods: [\"totp\"], .. }}"
            )
        );
        let stepped = StepUpState {
            expires_at: at.to_owned(),
            csrf_token: "5".repeat(64),
            recovery_codes_remaining: Some(9),
        };
        assert_eq!(
            format!("{stepped:?}"),
            format!("StepUpState {{ expires_at: {at:?}, recovery_codes_remaining: Some(9), .. }}")
        );
    }

    #[test]
    fn only_a_recovery_code_says_how_many_are_left() {
        assert_eq!(codes_left(Used::Totp), None);
        assert_eq!(codes_left(Used::RecoveryCode { remaining: 0 }), Some(0));
        assert_eq!(codes_left(Used::RecoveryCode { remaining: 9 }), Some(9));
    }

    /// A request of `session` as it reaches a handler behind the guard.
    fn request_of(session: &Session, body: &serde_json::Value) -> Request<Body> {
        let mut request = Request::builder()
            .method("POST")
            .uri("/")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let _previous = request
            .extensions_mut()
            .insert(Authentication::Session(session.clone()));
        request
    }

    /// #305: a session that ends while its request is handled gets one answer from every route
    /// that rotates it, changes nothing, and is no failed attempt.
    #[tokio::test]
    async fn a_session_that_ended_meanwhile_gets_one_answer_everywhere() {
        let state = crate::state::tests::state();
        let db = state.database();
        let now = state.now_millis();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, now)
            .unwrap();
        let hash = state.accounts().passwords().hash_now(PASSWORD).unwrap();
        let _ended = db.set_password(alice.id, &hash, None, now).unwrap();
        let session = db
            .create_session(
                &stuffcloud_db::NewSession {
                    user_id: alice.id,
                    token_hash: token_hash(&new_token().unwrap()),
                    csrf_hash: token_hash(&new_token().unwrap()),
                    replaces: None,
                    max_per_user: None,
                },
                &state.auth().timeouts,
                now,
            )
            .unwrap();
        let secret = Secret::from_bytes(random().unwrap());
        assert_eq!(
            db.begin_totp(alice.id, &secret, Some(session.id), now)
                .unwrap(),
            Enrolment::Started
        );
        // The guard has let the requests through, and then the session ends.
        assert!(db.end_session(session.id, now).unwrap());
        let step = u64::try_from(step_at(state.now_millis().div_euclid(1000))).unwrap();
        let code = format!("{:06}", code_at(&secret, step).value());
        let replies = [
            step_up(
                State(state.clone()),
                request_of(&session, &serde_json::json!({"password": PASSWORD})),
            )
            .await,
            confirm_totp(
                State(state.clone()),
                request_of(&session, &serde_json::json!({"code": code})),
            )
            .await,
            disable_totp(
                State(state.clone()),
                request_of(&session, &serde_json::json!({})),
            )
            .await,
        ];
        for reply in replies {
            assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
            let bytes = to_bytes(reply.into_body(), usize::MAX).await.unwrap();
            let problem: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(problem["detail"], "the session has ended");
        }
        assert_eq!(
            db.second_factor_status(alice.id, now).unwrap().totp,
            TotpState::Pending
        );
        assert_eq!(state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_recovery_set_has_ten_codes_each_with_a_salt_of_its_own() {
        let (codes, entries) = new_recovery_set().unwrap();
        assert_eq!(codes.len(), COUNT);
        assert_eq!(entries.len(), COUNT);
        let mut salts: Vec<[u8; SALT_BYTES]> = entries.iter().map(|entry| entry.salt).collect();
        // Every entry is the one of its code with its own salt, and nothing is all zeros (an
        // unfilled buffer).
        for (code, entry) in codes.iter().zip(&entries) {
            assert_eq!(*entry, recovery_entry(code, entry.salt));
            assert_ne!(entry.salt, [0; SALT_BYTES]);
        }
        salts.sort_unstable();
        salts.dedup();
        assert_eq!(salts.len(), COUNT, "no two codes share a salt");
        // The next set shares neither a code nor a salt with this one.
        let (other_codes, other_entries) = new_recovery_set().unwrap();
        for (code, entry) in other_codes.iter().zip(&other_entries) {
            assert!(!codes.contains(code));
            assert!(entries.iter().all(|old| old.salt != entry.salt));
        }
    }

    #[test]
    fn the_shown_codes_are_the_text_of_the_stored_ones() {
        let (codes, _entries) = new_recovery_set().unwrap();
        let shown = show_codes(&codes, 1_763_510_400_000).unwrap();
        assert_eq!(shown.generated_at, "2025-11-19T00:00:00Z");
        assert_eq!(shown.codes.len(), COUNT);
        for (text, code) in shown.codes.iter().zip(&codes) {
            assert_eq!(RecoveryCode::parse(text).unwrap(), *code);
        }
    }
}
