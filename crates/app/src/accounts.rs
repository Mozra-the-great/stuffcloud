//! Local accounts (A-03, SPEC 6, ADR 0005 addendum "local accounts"): log in, register, redeem a
//! password reset, change the password, and the account's own profile.
//!
//! - `POST /api/v1/auth/login` (public): login name or e-mail address and password. An unknown
//!   account, a service account, an account without a password and a wrong password get the
//!   same answer (401 `invalid-credentials`, byte for byte), after the same work: one Argon2
//!   check, against a dummy hash when there is no stored one. The throttles
//!   ([`crate::throttle`]) reserve the attempt before anything is looked up and count by the
//!   typed text, so they treat unknown and known accounts alike too; once the lookup found an
//!   account, its id is counted as well. An account throttled by its id (failures under its
//!   other name) gets the same 401 after a check against the dummy hash, so the password is not
//!   tried and the answer does not tell that the two names belong together. A success starts a new session
//!   (the presented session ends: no fixation) and answers with the session state and its new
//!   CSRF token. The check runs outside any transaction, so the session (or the challenge) is
//!   started only while the stored hash is still the one the password was checked against
//!   ([`stuffcloud_db::Database::complete_password_login`]): a reset or change that committed
//!   during the check wins, and the login gets the 401 of a wrong password (#307).
//!   An account with a second factor ([`crate::second_factor`]) gets 202 and a challenge after
//!   the right password instead of a session; the second step completes the login.
//! - `POST /api/v1/auth/register` (public): creates an account as the sign-up mode allows
//!   (`open`, `invite-only` with an invitation, never in `oidc-only`) and logs it in.
//! - `POST /api/v1/auth/password-reset` (public): redeems a reset token (single use, 60 minutes)
//!   and sets a new password; every session of the account ends.
//! - `GET /api/v1/account` and `POST /api/v1/account/password` (`account:read` / `account:write`):
//!   the own profile, and a password change that needs the current password and ends the
//!   account's other sessions.
//!
//! Anonymous writes pass the `Origin` and CSRF checks of [`crate::auth::authenticate`] like
//! every other write (#134), so a foreign page cannot log a browser in or register it.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::request::Parts;
use axum::http::{HeaderName, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::{
    Email, Identifier, Login, LoginRequest, PasswordChangeRequest, PasswordContext,
    PasswordProblem, PasswordResetRequest, RegisterRequest,
};
use stuffcloud_core::body::{Action, BodyError, parse_action};
use stuffcloud_core::client_ip::{Bucket, ProxyList, client_address, unlisted_proxy};
use stuffcloud_core::field::{FieldError, FieldErrorCode, JsonPointer};
use stuffcloud_core::session::{MINUTE_MS, Role, UserKind};
use stuffcloud_core::settings::{Signup, SignupMode};
use stuffcloud_core::token::Token;
use stuffcloud_db::auth::{USER_KIND, actor};
use stuffcloud_db::{
    CheckedLogin, Database, NewAccount, PasswordChange, PasswordLogin, Registration, Session, User,
    token_hash,
};
use utoipa::ToSchema;

use crate::access::{
    Attempt, SECOND_FACTOR_OVERDUE, admitted, audit_attempt, flush_audit_gap, note_audit_gap,
};
use crate::account_sign_in::access_until;
use crate::auth::{
    Authentication, IssuedTokens, new_session, new_token, note_rejection, start_session,
};
use crate::passkeys::is_usable;
use crate::password::{PasswordOf, Passwords};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{read_body, require_json, rfc3339};
use crate::sampler::{KeyedLimiter, LogSampler};
use crate::second_factor::{SecondFactorChallenge, challenge_response};
use crate::sessions::{SessionState, describe};
use crate::settings::KIND as SETTINGS_KIND;
use crate::state::AppState;
use crate::throttle::{Reservation, Throttles, account_key, id_key};

/// Route of the login below `/api/v1`.
pub const LOGIN_PATH: &str = "/auth/login";
/// Route of the registration below `/api/v1`.
pub const REGISTER_PATH: &str = "/auth/register";
/// Route of the reset redemption below `/api/v1`.
pub const RESET_PATH: &str = "/auth/password-reset";
/// Route of the own account below `/api/v1`.
pub const ACCOUNT_PATH: &str = "/account";
/// Route of the password change below `/api/v1`.
pub const PASSWORD_PATH: &str = "/account/password";

/// How long a password reset token is valid (60 minutes).
pub const RESET_TTL_MS: i64 = 60 * MINUTE_MS;

/// A failed login of a known account is audited at most once per this interval per account.
pub const LOGIN_AUDIT_INTERVAL: Duration = Duration::from_mins(1);

/// Audit action of a failed login of an existing account (internal id only).
pub const LOGIN_FAILED: &str = "login.failed";

/// Metric label of a failed login.
pub const REASON_LOGIN_FAILED: &str = "login_failed";
/// Metric label of an attempt refused by a throttle.
pub const REASON_THROTTLED: &str = "throttled";
/// Metric label of a registration the sign-up mode refuses.
pub const REASON_SIGNUP_CLOSED: &str = "signup_closed";

/// Metric label of a request to host without an account that does not surely come from the local network.
pub const REASON_NOT_LOCAL: &str = "not_local";

/// The detail of every failed login, whatever the reason.
pub const INVALID_CREDENTIALS: &str = "the login name, e-mail address or password is wrong";

/// The `X-Forwarded-For` request header.
const FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");
/// The `Forwarded` request header (RFC 7239).
const FORWARDED: HeaderName = HeaderName::from_static("forwarded");

/// The warning about an unlisted reverse proxy is logged at most once per this interval.
pub const PROXY_WARNING_INTERVAL: Duration = Duration::from_hours(1);

/// The account machinery of the running app: password hashing, throttles, the trusted proxies.
#[derive(Debug)]
pub struct Accounts {
    passwords: Passwords,
    throttles: Throttles,
    pub(crate) trusted_proxies: ProxyList,
    login_audit: KeyedLimiter<i64>,
    proxy_warning: LogSampler,
}

impl Accounts {
    /// Puts the pieces together.
    #[must_use]
    pub fn new(passwords: Passwords, trusted_proxies: ProxyList) -> Self {
        Self {
            passwords,
            throttles: Throttles::default(),
            trusted_proxies,
            login_audit: KeyedLimiter::new(LOGIN_AUDIT_INTERVAL, crate::throttle::CAPACITY),
            proxy_warning: LogSampler::new(PROXY_WARNING_INTERVAL),
        }
    }

    /// Password hashing and policy.
    #[must_use]
    pub const fn passwords(&self) -> &Passwords {
        &self.passwords
    }

    /// The throttles.
    #[must_use]
    pub const fn throttles(&self) -> &Throttles {
        &self.throttles
    }
}

/// `GET /api/v1/account`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountProfile {
    /// Login name.
    pub login: String,
    /// E-mail address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Role.
    pub role: Role,
    /// Account kind.
    pub kind: UserKind,
    /// Creation time (RFC 3339, UTC).
    pub created_at: String,
    /// Whether the account has a password (accounts of the identity provider may not).
    pub has_password: bool,
    /// Whether an admin restricted the account to the login through the sign-in provider (ADR 0081): it has no other way in, and can set
    /// up none.
    pub provider_only: bool,
    /// Only then: until when its sessions and API tokens work without another login through the provider (RFC 3339, UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_access_until: Option<String>,
}

/// Reads and parses the JSON body of an action.
///
/// # Errors
///
/// 415, 413, 400 or 422 (every invalid field).
pub async fn parse_body<T: Action>(parts: &Parts, body: Body) -> Result<T, Problem> {
    require_json(&parts.headers)?;
    let bytes = read_body(parts, body).await?;
    action_of(&bytes)
}

/// The document of an action that has arrived.
///
/// # Errors
///
/// 400, 422.
pub(crate) fn action_of<T: Action>(bytes: &[u8]) -> Result<T, Problem> {
    parse_action(bytes).map_err(|error| match error {
        BodyError::Malformed(message) => Problem::with_detail(
            ProblemKind::MalformedBody,
            format!("the body is not valid JSON: {message}"),
        ),
        BodyError::Invalid(errors) => Problem::validation(errors),
    })
}

/// The client of a request, as the throttles see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Client {
    /// The throttle key: the TCP peer, or behind a trusted proxy the address it forwarded
    /// ([`client_address`]).
    pub bucket: Bucket,
    /// Whether a known address may skip the account rule: not when that address is probably one of a
    /// reverse proxy nobody listed ([`unlisted_proxy`]), which stands for every client.
    pub exemptions: bool,
}

/// How a request came here, as far as it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Route<'a> {
    /// The TCP peer; `None` without connection information.
    pub(crate) peer: Option<IpAddr>,
    /// The values of `X-Forwarded-For`.
    pub(crate) forwarded: Vec<&'a [u8]>,
    /// Whether a header says that the request was forwarded.
    pub(crate) forwarding: bool,
}

/// See [`Route`].
pub(crate) fn route_of(parts: &Parts) -> Route<'_> {
    let forwarded: Vec<&[u8]> = parts
        .headers
        .get_all(FORWARDED_FOR)
        .iter()
        .map(axum::http::HeaderValue::as_bytes)
        .collect();
    Route {
        peer: parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip()),
        forwarding: !forwarded.is_empty() || parts.headers.contains_key(FORWARDED),
        forwarded,
    }
}

/// The client of a request. Without connection information (a request handed to the router
/// directly) the unspecified address stands in. A request that came through a proxy missing from
/// `STUFFCLOUD_TRUSTED_PROXIES`, or through a listed one that names no client ([`unlisted_proxy`],
/// #307, #327), logs a warning, at most once per [`PROXY_WARNING_INTERVAL`] (it names no address).
/// Without a list, a local peer that sends no forwarding headers is not worth one: it may be a
/// person on the same machine.
#[must_use]
pub fn client_of(state: &AppState, parts: &Parts) -> Client {
    let Route {
        peer,
        forwarded,
        forwarding,
    } = route_of(parts);
    let peer = peer.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let accounts = state.accounts();
    let unlisted = unlisted_proxy(peer, &forwarded, &accounts.trusted_proxies, forwarding);
    if unlisted
        && (forwarding || !accounts.trusted_proxies.is_empty())
        && let Some(suppressed) = accounts.proxy_warning.admit()
    {
        tracing::warn!(
            target: "stuffcloud::security",
            suppressed,
            "the client address of a request is probably that of a reverse proxy: STUFFCLOUD_TRUSTED_PROXIES does not list every proxy in front of the app (it is empty or misses a proxy's current address), or a listed proxy sends no usable X-Forwarded-For. Every client behind it shares one login throttle and no address is exempt from the account rule; list the address or network of every proxy, and let each one set X-Forwarded-For"
        );
    }
    Client {
        bucket: Bucket::of(client_address(peer, &forwarded, &accounts.trusted_proxies)),
        exemptions: !unlisted,
    }
}

/// The sign-up mode now (the default when the settings group was never written).
///
/// # Errors
///
/// An internal problem when the database fails or holds a broken document.
pub async fn signup_mode(state: &AppState) -> Result<SignupMode, Problem> {
    let stored = state.db(|db| db.get(SETTINGS_KIND, Signup::GROUP)).await?;
    match stored {
        None => Ok(SignupMode::default()),
        Some(stored) => serde_json::from_str::<Signup>(&stored.body)
            .map(|signup| signup.mode)
            .map_err(|error| Problem::internal(&error)),
    }
}

pub(crate) fn throttled(state: &AppState, wait_ms: i64, method: &str) -> Problem {
    note_rejection(state, REASON_THROTTLED, method);
    Problem::too_many_requests(wait_ms)
}

/// Hands the value of a step of the server back with the reservation. An error of such a step
/// (the database, the random source) is not the caller's: the reservation is refunded, so a
/// right password or code never counts as a wrong attempt (#305).
pub(crate) fn or_refund<T>(
    reservation: Reservation<'_>,
    result: Result<T, Problem>,
) -> Result<(Reservation<'_>, T), Problem> {
    match result {
        Ok(value) => Ok((reservation, value)),
        Err(problem) => {
            reservation.refund();
            Err(problem)
        }
    }
}

/// Checks a password with the reservation held: a refusal for a full hashing queue gives the
/// reservation back (nothing was checked), any other error books it as a failure.
pub(crate) async fn verify_reserved<'a>(
    state: &AppState,
    reservation: Reservation<'a>,
    password: &str,
    stored: Option<&str>,
    method: &str,
) -> Result<(Reservation<'a>, crate::password::Verified), Problem> {
    match state.accounts().passwords().verify(password, stored).await {
        Ok(verdict) => Ok((reservation, verdict)),
        Err(problem) if problem.kind() == ProblemKind::TooManyRequests => {
            reservation.refund();
            note_rejection(state, REASON_THROTTLED, method);
            Err(problem)
        }
        Err(problem) => Err(problem),
    }
}

pub(crate) fn field(name: &str, code: FieldErrorCode, detail: &str) -> Problem {
    Problem::validation(vec![FieldError::new(
        JsonPointer::root().key(name),
        code,
        detail,
    )])
}

/// The verdict on a new password, as field errors at `pointer`: the policy, and when that holds whether the password is easy to
/// guess for somebody who knows the account.
async fn check_new_password(
    passwords: &Passwords,
    password: &str,
    context: &PasswordContext<'_>,
    pointer: &str,
) -> Result<(), Problem> {
    let pointer = JsonPointer::root().key(pointer);
    let errors =
        passwords
            .policy()
            .field_errors(password, context, passwords.breached(password), &pointer);
    if !errors.is_empty() {
        return Err(Problem::validation(errors));
    }
    let names = [context.login, context.email.unwrap_or_default()];
    if passwords
        .easy(password, &names, PasswordOf::Account)
        .await?
    {
        return Err(Problem::validation(vec![
            PasswordProblem::Easy.field_error(&pointer),
        ]));
    }
    Ok(())
}

/// The answer to a started session: the session state with the new CSRF token, and both
/// cookies.
pub(crate) fn session_response(
    state: &AppState,
    status: StatusCode,
    session: &Session,
    tokens: &IssuedTokens,
) -> Result<Response, Problem> {
    logged_in_response(state, status, session, tokens, None)
}

/// [`session_response`] for a login that a recovery code may have completed: with how many
/// recovery codes are left then.
pub(crate) fn logged_in_response(
    state: &AppState,
    status: StatusCode,
    session: &Session,
    tokens: &IssuedTokens,
    recovery_codes_remaining: Option<u64>,
) -> Result<Response, Problem> {
    let timeouts = state.auth().timeouts;
    let body = SessionState {
        recovery_codes_remaining,
        ..describe(session, &tokens.csrf, timeouts, state.now_millis())?
    };
    let mut response = (status, Json(body)).into_response();
    let max_age = timeouts.remaining_secs(session.created_at, state.now_millis());
    tokens.set_cookies(response.headers_mut(), max_age);
    Ok(response)
}

/// Audits a failed login of an existing account in the background (at most once a minute per
/// account), so the answer does not wait for a database write that an unknown account would
/// not cause.
pub(crate) fn audit_failed_login(state: &AppState, user_id: i64) {
    let limit = &state.accounts().login_audit;
    if !admitted(state, limit.ask(user_id)) {
        return;
    }
    let state = state.clone();
    let now = state.now_millis();
    let _task = tokio::spawn(async move {
        let in_job = state.clone();
        let _written = state
            .db(move |db| {
                write_failed_login(&in_job, db, user_id, now);
                Ok(())
            })
            .await;
    });
}

/// Writes the row of a failed login that the limit admitted, and tells the limit what became of it:
/// a row that was not written gives the minute of the account back, after a pause for every account
/// (#367).
fn write_failed_login(state: &AppState, db: &Database, user_id: i64, now: i64) {
    let limit = &state.accounts().login_audit;
    let who = actor(user_id);
    match db.record_security_event(
        Some(&who),
        LOGIN_FAILED,
        USER_KIND,
        &user_id.to_string(),
        now,
    ) {
        Ok(()) => flush_audit_gap(state, limit.succeeded()),
        Err(error) => {
            limit.failed(&user_id);
            // Logs the cause.
            let _logged = Problem::database(&error);
            note_audit_gap(state);
        }
    }
}

/// The stored password (PHC string) of an account by its internal id: what the password change
/// and the step-up check the caller's own password against. By id, not by name, so a stored
/// login name that today's rules would refuse cannot break them (#307).
pub(crate) async fn stored_password(
    state: &AppState,
    user_id: i64,
) -> Result<Option<String>, Problem> {
    state.db(move |db| db.password_hash(user_id)).await
}

/// The answer to a failed login, whatever the reason: the attempt counts as a failure, and a
/// known account's failure is audited.
fn refuse_login(
    state: &AppState,
    reservation: Reservation<'_>,
    account: Option<i64>,
    reason: &'static str,
    method: &str,
    now: i64,
) -> Problem {
    reservation.failed(now);
    note_rejection(state, reason, method);
    if let Some(user_id) = account {
        audit_failed_login(state, user_id);
    }
    Problem::with_detail(ProblemKind::InvalidCredentials, INVALID_CREDENTIALS)
}

/// The write of a login whose password matched `verified`: new session and challenge tokens,
/// and one write transaction that uses one of them, only while the password is still the one
/// just checked (#307).
async fn complete_login(
    state: &AppState,
    parts: &Parts,
    user_id: i64,
    verified: String,
    rehash: Option<String>,
) -> Result<(PasswordLogin, IssuedTokens, Token), Problem> {
    let tokens = IssuedTokens::generate()?;
    let new = new_session(state, parts, user_id, &tokens);
    let challenge = new_token()?;
    let challenge_hash = token_hash(&challenge);
    let timeouts = state.auth().timeouts;
    let rp_id = state.passkeys().rp_id().map(str::to_owned);
    let now = state.now_millis();
    let outcome = state
        .db(move |db| {
            db.complete_password_login(
                &CheckedLogin {
                    session: &new,
                    is_usable: &|passkey| is_usable(passkey, rp_id.as_deref()),
                    challenge: &challenge_hash,
                    verified: &verified,
                    rehash: rehash.as_deref(),
                },
                &timeouts,
                now,
            )
        })
        .await?;
    Ok((outcome, tokens, challenge))
}

async fn login_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let login: LoginRequest = parse_body(&parts, body).await?;
    let method = parts.method.as_str();
    let client = client_of(state, &parts);
    let throttles = state.accounts().throttles();
    let now = state.now_millis();
    let mut reservation = throttles
        .reserve_login(
            client.bucket,
            account_key(&login.login),
            client.exemptions,
            now,
        )
        .map_err(|wait| throttled(state, wait, method))?;
    let record = match Identifier::from_input(&login.login) {
        Some(identifier) => state.db(move |db| db.password_record(&identifier)).await?,
        None => None,
    };
    // The account's own count, whichever name was typed. When it refuses, the password is
    // checked against the dummy hash only: the same work and the same answer as a wrong one.
    let id_throttled = record.as_ref().is_some_and(|record| {
        reservation
            .add_account(id_key(record.user.id), now)
            .is_err()
    });
    let stored = record
        .as_ref()
        .filter(|record| record.user.kind == UserKind::Person && !id_throttled)
        .and_then(|record| record.hash.clone());
    let (reservation, verdict) = verify_reserved(
        state,
        reservation,
        &login.password,
        stored.as_deref(),
        method,
    )
    .await?;
    let user: User = match record {
        Some(record) if verdict.matches => record.user,
        other => {
            let reason = if id_throttled {
                REASON_THROTTLED
            } else {
                REASON_LOGIN_FAILED
            };
            let account = other.map(|record| record.user.id);
            return Err(refuse_login(
                state,
                reservation,
                account,
                reason,
                method,
                now,
            ));
        }
    };
    let user_id = user.id;
    // A match needs a stored hash, so `verified` is never empty here; were it, no stored
    // password equals it and the login fails below.
    let verified = stored.unwrap_or_default();
    let (outcome, tokens, challenge) =
        complete_login(state, &parts, user_id, verified, verdict.rehash).await?;
    match outcome {
        PasswordLogin::Session(session) => {
            reservation.succeeded(now);
            session_response(state, StatusCode::OK, &session, &tokens)
        }
        // An account with a second factor is not logged in yet: the password was right, nothing
        // more. No success is booked (the account's failures stay, the address does not become
        // known); the second step books it.
        PasswordLogin::Challenge {
            expires_at,
            methods,
        } => {
            reservation.refund();
            challenge_response(&challenge, expires_at, methods)
        }
        // As above: the password was right, and nobody is logged in. Only here does the answer say what is wrong with the account.
        PasswordLogin::FactorOverdue => {
            reservation.refund();
            note_rejection(state, SECOND_FACTOR_OVERDUE, method);
            Err(Problem::factor_overdue())
        }
        // A reset or change committed while the password was checked: the password given is
        // no longer the account's, so the login fails as with a wrong one.
        PasswordLogin::PasswordChanged => Err(refuse_login(
            state,
            reservation,
            Some(user_id),
            REASON_LOGIN_FAILED,
            method,
            now,
        )),
    }
}

/// `POST /api/v1/auth/login`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "auth",
    operation_id = "login",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session (browsers; API clients use a token instead of logging in)"),
    ),
    request_body(content = LoginRequest, description = "Login name or e-mail address, and the password"),
    responses(
        (status = 200, description = "Logged in: the new session and its CSRF token (sets both cookies; the previous session of the browser has ended)", body = SessionState),
        (status = 202, description = "The password is right and the account has a second factor: nothing is logged in yet. Send the challenge with a code to POST /api/v1/auth/login/second-factor, or, when `methods` lists `passkey`, to POST /api/v1/auth/passkey/options", body = SecondFactorChallenge),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Wrong login or password (the same answer for an unknown account)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The password is right, but the time for setting up the second factor that the instance asks for is over: an admin has to release the account (second-factor-overdue), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields (empty or too long)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn login(State(state): State<AppState>, request: Request<Body>) -> Response {
    login_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Whether the sign-up mode allows this registration.
fn admit_registration(
    state: &AppState,
    mode: SignupMode,
    invited: bool,
    method: &str,
) -> Result<(), Problem> {
    let refusal = match (mode, invited) {
        (SignupMode::Open, _) | (SignupMode::InviteOnly, true) => return Ok(()),
        (SignupMode::InviteOnly, false) => {
            "registration needs an invitation (sign-up mode invite-only)"
        }
        (SignupMode::OidcOnly, _) => {
            "local registration is closed (sign-up mode oidc-only); log in through the identity provider"
        }
    };
    note_rejection(state, REASON_SIGNUP_CLOSED, method);
    Err(Problem::with_detail(ProblemKind::SignupClosed, refusal))
}

async fn register_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: RegisterRequest = parse_body(&parts, body).await?;
    let method = parts.method.as_str();
    let (Ok(login), Ok(email)) = (Login::parse(&form.login), Email::parse(&form.email)) else {
        return Err(Problem::internal(&"a validated registration did not parse"));
    };
    let invitation = form
        .invitation
        .as_deref()
        .map(|text| Token::parse(text.as_bytes()).map(|token| token_hash(&token)))
        .transpose()
        .map_err(|error| Problem::internal(&error))?;
    let mode = signup_mode(state).await?;
    admit_registration(state, mode, invitation.is_some(), method)?;
    if let Some(wait) = state
        .accounts()
        .throttles()
        .register_attempt(client_of(state, &parts).bucket, state.now_millis())
    {
        return Err(throttled(state, wait, method));
    }
    let passwords = state.accounts().passwords();
    check_new_password(
        passwords,
        &form.password,
        &PasswordContext {
            login: login.as_str(),
            email: Some(email.as_str()),
        },
        "password",
    )
    .await?;
    let hash = passwords.hash(&form.password).await?;
    let now = state.now_millis();
    let registration = state
        .db(move |db| {
            db.register(
                &NewAccount {
                    login: &login,
                    email: Some(&email),
                    role: Role::User,
                    password_hash: &hash,
                },
                invitation.as_ref(),
                now,
            )
        })
        .await?;
    let user = match registration {
        Registration::Created(user) => user,
        Registration::LoginTaken => {
            return Err(field(
                "login",
                FieldErrorCode::Taken,
                "this login name is taken",
            ));
        }
        Registration::EmailTaken => {
            return Err(field(
                "email",
                FieldErrorCode::Taken,
                "another account has this e-mail address",
            ));
        }
        Registration::InvitationInvalid => {
            return Err(field(
                "invitation",
                FieldErrorCode::InvalidValue,
                "the invitation is unknown, used or expired",
            ));
        }
        Registration::InvitationForAnotherEmail => {
            return Err(field(
                "email",
                FieldErrorCode::InvalidValue,
                "the invitation is for another e-mail address",
            ));
        }
    };
    let (session, tokens) = start_session(state, &parts, user.id).await?;
    session_response(state, StatusCode::CREATED, &session, &tokens)
}

/// `POST /api/v1/auth/register`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/register",
    tag = "auth",
    operation_id = "register",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = RegisterRequest, description = "The new account; `invitation` is required in the sign-up mode invite-only"),
    responses(
        (status = 201, description = "Registered and logged in: the new session and its CSRF token (sets both cookies)", body = SessionState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The sign-up mode does not allow this registration (signup-closed), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the rules of login name and e-mail address, the password policy, a taken login name or address, an unknown, used or expired invitation", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many registrations from this client; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt"))),
    ),
)]
pub async fn register(State(state): State<AppState>, request: Request<Body>) -> Response {
    register_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The answer to a reset token that does not work.
fn invalid_reset_token() -> Problem {
    field(
        "token",
        FieldErrorCode::InvalidValue,
        "the reset link is unknown, used or expired",
    )
}

async fn reset_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: PasswordResetRequest = parse_body(&parts, body).await?;
    let client = client_of(state, &parts);
    let now = state.now_millis();
    let reservation = state
        .accounts()
        .throttles()
        .reserve_client(client.bucket, now)
        .map_err(|wait| throttled(state, wait, parts.method.as_str()))?;
    let hash = Token::parse(form.token.as_bytes())
        .map(|token| token_hash(&token))
        .map_err(|error| Problem::internal(&error))?;
    let Some(profile) = state
        .db(move |db| db.password_reset_target(&hash, now))
        .await?
    else {
        reservation.failed(now);
        return Err(invalid_reset_token());
    };
    // A valid token is no guess: nothing counts against the address.
    reservation.refund();
    let passwords = state.accounts().passwords();
    check_new_password(
        passwords,
        &form.password,
        &PasswordContext {
            login: &profile.user.login,
            email: profile.email.as_deref(),
        },
        "password",
    )
    .await?;
    let new_hash = passwords.hash(&form.password).await?;
    let end_edit_links = form.end_edit_links;
    let now = state.now_millis();
    let counts = state.clone();
    let redeemed = state
        .db(move |db| {
            let redeemed = db.redeem_password_reset(&hash, &new_hash, end_edit_links, now)?;
            if let Some(user) = &redeemed {
                // Every session of the account has ended, and its failed attempts with it (#331).
                // In here, because this runs to its end also when the client hangs up (#342).
                counts.accounts().throttles().forget_sessions(user.id);
            }
            Ok(redeemed)
        })
        .await?;
    match redeemed {
        Some(_user) => Ok(StatusCode::NO_CONTENT.into_response()),
        // Redeemed or expired in between.
        None => Err(invalid_reset_token()),
    }
}

/// `POST /api/v1/auth/password-reset`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/password-reset",
    tag = "auth",
    operation_id = "resetPassword",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PasswordResetRequest, description = "The token of the reset link and the new password"),
    responses(
        (status = 204, description = "The password is set; every session and every API token of the account has ended, and with `end_edit_links` every edit link of its texts (log in with the new password)"),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: an unknown, used or expired token, the password policy", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failures from this client; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt"))),
    ),
)]
pub async fn reset_password(State(state): State<AppState>, request: Request<Body>) -> Response {
    reset_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The account behind a request; the guard admits only requests that have one.
pub(crate) fn caller(parts: &Parts) -> Result<Authentication, Problem> {
    let authentication = Authentication::of(parts);
    if authentication.user().is_some() {
        Ok(authentication)
    } else {
        Err(Problem::with_detail(
            ProblemKind::Unauthenticated,
            "this needs a login or an API token",
        ))
    }
}

async fn profile_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let authentication = caller(&parts)?;
    let user_id = authentication.user().map_or(0, |user| user.id);
    let profile = state
        .db(move |db| db.profile(user_id))
        .await?
        .ok_or_else(|| Problem::with_detail(ProblemKind::NotFound, "the account does not exist"))?;
    Ok(Json(AccountProfile {
        login: profile.user.login,
        email: profile.email,
        role: profile.user.role,
        kind: profile.user.kind,
        created_at: rfc3339(profile.user.created_at)?,
        has_password: profile.has_password,
        provider_only: profile.provider_access.is_some(),
        provider_access_until: access_until(profile.provider_access, state.now_millis())?,
    })
    .into_response())
}

/// `GET /api/v1/account`.
#[utoipa::path(
    get,
    path = "/api/v1/account",
    tag = "account",
    operation_id = "getAccount",
    responses(
        (status = 200, description = "The own account", body = AccountProfile),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_account(State(state): State<AppState>, request: Request<Body>) -> Response {
    profile_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The detail of the 401 for a password change that another one overtook: the current password it
/// gave is no longer the account's, and nothing was written (#327).
pub const PASSWORD_CHANGED: &str =
    "the password was changed while this request ran; log in with the new one";

async fn change_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let authentication = caller(&parts)?;
    let form: PasswordChangeRequest = parse_body(&parts, body).await?;
    let Some(user) = authentication.user().cloned() else {
        return Err(Problem::internal(
            &"an authenticated caller without an account",
        ));
    };
    let client = client_of(state, &parts);
    let method = parts.method.as_str();
    // The route needs a session with a step-up, so the attempt counts with those of the
    // account's sessions: strangers who fail logins cannot hold it back (#305).
    let attempt = state
        .accounts()
        .throttles()
        .reserve_in_session(client.bucket, user.id, state.now_millis())
        .map_err(|wait| throttled(state, wait, method))?
        .unchecked();
    // Until the password is checked, whatever ends the request gives the place back: an ended
    // session, an error of the server or a client that hangs up (#354).
    state.still_admits(&authentication).await?;
    let user_id = user.id;
    let profile = state
        .db(move |db| db.profile(user_id))
        .await
        .and_then(|profile| {
            profile.ok_or_else(|| {
                Problem::with_detail(ProblemKind::NotFound, "the account does not exist")
            })
        })?;
    let stored = stored_password(state, user_id).await?;
    let (reservation, verdict) = verify_reserved(
        state,
        attempt.checking(),
        &form.current_password,
        stored.as_deref(),
        method,
    )
    .await?;
    if !verdict.matches {
        reservation.failed(state.now_millis());
        note_rejection(state, REASON_LOGIN_FAILED, method);
        audit_attempt(state, user_id, Attempt::PasswordChange).await;
        return Err(field(
            "current_password",
            FieldErrorCode::InvalidValue,
            "the current password is wrong",
        ));
    }
    // The guess is over: the password was right. A request that is cancelled before this point
    // drops the reservation, which books a failure, so cancelling makes no guess free; one
    // cancelled after it has guessed nothing.
    reservation.refund();
    let passwords = state.accounts().passwords();
    check_new_password(
        passwords,
        &form.new_password,
        &PasswordContext {
            login: &user.login,
            email: profile.email.as_deref(),
        },
        "new_password",
    )
    .await?;
    let hash = passwords.hash(&form.new_password).await?;
    let keep = authentication.session().map(|session| session.id);
    let now = state.now_millis();
    // A match needs a stored hash, so `verified` is never empty here; were it, no stored
    // password equals it and nothing is written.
    let verified = stored.unwrap_or_default();
    let outcome = state
        .db_as(&authentication, move |db| {
            db.change_password(user_id, &verified, &hash, keep, now)
        })
        .await?;
    match outcome {
        PasswordChange::Changed { .. } => Ok(StatusCode::NO_CONTENT.into_response()),
        PasswordChange::PasswordChanged => Err(Problem::with_detail(
            ProblemKind::Unauthenticated,
            PASSWORD_CHANGED,
        )),
    }
}

/// `POST /api/v1/account/password`.
#[utoipa::path(
    post,
    path = "/api/v1/account/password",
    tag = "account",
    operation_id = "changePassword",
    params(
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = PasswordChangeRequest, description = "The current and the new password"),
    responses(
        (status = 204, description = "The password is changed; every other session of the account has ended"),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:write, a token was used (this operation needs a browser session with a recent step-up), the session has not confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: a wrong current password, the password policy", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many wrong passwords; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn change_password(State(state): State<AppState>, request: Request<Body>) -> Response {
    change_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documented_durations_hold() {
        // A reset link is valid for 60 minutes; the failed-login audit row is written once a
        // minute per account.
        assert_eq!(RESET_TTL_MS, 3_600_000);
        assert_eq!(LOGIN_AUDIT_INTERVAL.as_secs(), 60);
    }

    #[test]
    fn registration_follows_the_sign_up_mode() {
        let state = crate::state::tests::state();
        assert!(admit_registration(&state, SignupMode::Open, false, "POST").is_ok());
        assert!(admit_registration(&state, SignupMode::Open, true, "POST").is_ok());
        assert!(admit_registration(&state, SignupMode::InviteOnly, true, "POST").is_ok());
        let refused =
            admit_registration(&state, SignupMode::InviteOnly, false, "POST").unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::SignupClosed);
        assert_eq!(
            refused.body().detail.as_deref(),
            Some("registration needs an invitation (sign-up mode invite-only)")
        );
        for invited in [false, true] {
            let refused =
                admit_registration(&state, SignupMode::OidcOnly, invited, "POST").unwrap_err();
            assert_eq!(
                refused.body().detail.as_deref(),
                Some(
                    "local registration is closed (sign-up mode oidc-only); log in through the identity provider"
                )
            );
        }
    }

    /// #367: a row of a failed login that could not be written used up the minute of its account. The
    /// key is given back, no account gets a try during the pause, and a written row ends the pause.
    #[test]
    fn a_failed_audit_row_of_a_login_gives_the_minute_back_after_a_pause() {
        let state = crate::state::tests::state_without_schema();
        let db = state.database();
        let limit = &state.accounts().login_audit;
        let before = std::time::Instant::now();
        assert!(limit.admit(7));
        // There is no table yet.
        write_failed_login(&state, &db, 7, 1000);
        for account in [7, 8] {
            assert!(!limit.admit_at(account, before));
        }
        assert!(limit.admit_at(7, std::time::Instant::now() + crate::sampler::FIRST_PAUSE));
        let _version = db.migrate().unwrap();
        write_failed_login(&state, &db, 7, 2000);
        let rows: Vec<_> = db
            .audit_log()
            .unwrap()
            .into_iter()
            .map(|row| (row.actor, row.action, row.kind, row.key))
            .collect();
        let written = (
            Some("user:7".to_owned()),
            LOGIN_FAILED.to_owned(),
            USER_KIND.to_owned(),
            "7".to_owned(),
        );
        assert_eq!(rows, [written]);
        // The written row keeps its minute; the others need not wait any more.
        assert!(!limit.admit_at(7, before));
        assert!(limit.admit_at(8, before));
    }

    /// #383: the same line of the log as for refused requests.
    #[tokio::test]
    async fn a_failed_login_that_is_not_recorded_is_a_noted_gap() {
        let state = crate::state::tests::state_without_schema();
        write_failed_login(&state, &state.database(), 7, 1000);
        assert_eq!(state.audit_gap_log().admit(), None, "the failed write");
        let state = crate::state::tests::state();
        let limit = &state.accounts().login_audit;
        assert!(limit.admit(7));
        // The minute of the account is no gap; the pause is one.
        audit_failed_login(&state, 7);
        limit.failed(&8);
        audit_failed_login(&state, 9);
        let log = state.audit_gap_log();
        assert_eq!(log.admit(), None, "the gap had its line");
        let later = std::time::Instant::now() + crate::state::AUDIT_GAP_LOG_INTERVAL;
        assert_eq!(log.admit_at(later), Some(1));
    }

    #[tokio::test]
    async fn a_login_that_finds_the_hashing_queue_full_is_refunded() {
        let passwords = Passwords::new(
            crate::password::Argon2Settings::CHEAPEST,
            stuffcloud_core::account::PasswordPolicy::default(),
            crate::password::Blocklist::default(),
            1,
        )
        .unwrap()
        // No queue at all; a mutant that lets it wait anyway waits only briefly (the bound itself
        // is tested in `password`).
        .with_queue(0, Duration::from_millis(100));
        let state = crate::state::tests::state_with_accounts(Accounts::new(
            passwords,
            ProxyList::default(),
        ));
        let _held = state.accounts().passwords().hold_slots();
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"login":"alice","password":"a long enough passphrase"}"#,
            ))
            .unwrap();
        let response = login(State(state.clone()), request).await;
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()["retry-after"], "1");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            problem["detail"],
            "the server is busy checking other passwords; try again in 1 second"
        );
        // Nothing was checked, so nothing counts: the reservation went back.
        assert_eq!(state.accounts().passwords().verifications(), 0);
        assert_eq!(state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    }

    #[tokio::test]
    async fn a_login_that_fails_with_an_error_counts_as_a_failure() {
        let state = crate::state::tests::state();
        let db = state.database();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 0)
            .unwrap();
        // A stored hash that is no PHC string: the check is an internal error, not "busy".
        let _ended = db
            .set_password(alice.id, "not a phc string", None, 0)
            .unwrap();
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"login":"alice","password":"a long enough passphrase"}"#,
            ))
            .unwrap();
        let response = login(State(state.clone()), request).await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        // The reservation was not refunded: the address and both account keys count it.
        assert_eq!(state.accounts().throttles().sizes(), [1, 2, 0, 0, 0]);
    }

    /// A state whose hashing has one slot and a queue, so a test can hold a login between
    /// reading the account and checking its password.
    fn one_slot_state() -> AppState {
        let passwords = Passwords::new(
            crate::password::Argon2Settings::CHEAPEST,
            stuffcloud_core::account::PasswordPolicy::default(),
            crate::password::Blocklist::default(),
            1,
        )
        .unwrap()
        .with_queue(4, Duration::from_secs(5));
        crate::state::tests::state_with_accounts(Accounts::new(passwords, ProxyList::default()))
    }

    fn login_request(password: &str) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({"login": "alice", "password": password}).to_string(),
            ))
            .unwrap()
    }

    /// Waits until `count` requests wait for a hashing slot (two seconds at most).
    async fn waiting_for_a_slot(state: &AppState, count: usize) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while state.accounts().passwords().waiting() != count {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the login never waited for a slot");
    }

    /// #307: a login that read the old hash and checks it while a reset commits starts no
    /// session, and does not write a new hash of the old password over the new one (the old
    /// hash here has other parameters, so the check makes a rehash).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_login_racing_a_password_reset_starts_nothing() {
        const OLD: &str = "the old long passphrase";
        let state = one_slot_state();
        let db = state.database();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 0)
            .unwrap();
        let other_parameters = Passwords::new(
            crate::password::Argon2Settings {
                memory_kib: 16,
                iterations: 1,
                parallelism: 1,
            },
            stuffcloud_core::account::PasswordPolicy::default(),
            crate::password::Blocklist::default(),
            1,
        )
        .unwrap();
        let old = other_parameters.hash_now(OLD).unwrap();
        let _ended = db.set_password(alice.id, &old, None, 0).unwrap();
        // The login reads the account and waits for the slot the test holds.
        let held = state.accounts().passwords().hold_slots();
        let racing = {
            let state = state.clone();
            tokio::spawn(async move { login(State(state), login_request(OLD)).await })
        };
        waiting_for_a_slot(&state, 1).await;
        // Meanwhile a reset link is redeemed.
        let link = token_hash(&Token::from_bytes([3; 32]));
        let _ = db
            .issue_password_reset(
                &Login::parse("alice").unwrap(),
                &link,
                None,
                10_000_000_000_000,
                1,
            )
            .unwrap();
        let new = state
            .accounts()
            .passwords()
            .hash_now("the new long passphrase")
            .unwrap();
        assert!(
            db.redeem_password_reset(&link, &new, false, 2)
                .unwrap()
                .is_some()
        );
        drop(held);
        let response = racing.await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(problem["detail"], INVALID_CREDENTIALS);
        // The password was checked once, nothing was started, the new password stands.
        assert_eq!(state.accounts().passwords().verifications(), 1);
        assert_eq!(db.session_count(alice.id).unwrap(), 0);
        assert_eq!(db.password_hash(alice.id).unwrap(), Some(new));
        // Counted like a wrong password: the address and both account keys.
        assert_eq!(state.accounts().throttles().sizes(), [1, 2, 0, 0, 0]);
        // Without a race the new password logs in, the old one does not.
        let fresh = login(State(state.clone()), login_request(OLD)).await;
        assert_eq!(fresh.status(), StatusCode::UNAUTHORIZED);
        let fresh = login(
            State(state.clone()),
            login_request("the new long passphrase"),
        )
        .await;
        assert_eq!(fresh.status(), StatusCode::OK);
        assert_eq!(db.session_count(alice.id).unwrap(), 1);
    }

    /// The same for a password change and an account with a second factor: the old password
    /// gets no challenge (the database test shows that none is stored).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_login_racing_a_password_change_opens_no_challenge() {
        const OLD: &str = "the old long passphrase";
        let state = one_slot_state();
        let db = state.database();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, 0)
            .unwrap();
        let old = state.accounts().passwords().hash_now(OLD).unwrap();
        let _ended = db.set_password(alice.id, &old, None, 0).unwrap();
        let secret = stuffcloud_core::totp::Secret::from_bytes(*b"12345678901234567890");
        let at = 1_000_000_i64;
        assert_eq!(
            db.begin_totp(alice.id, &secret, None, at).unwrap(),
            stuffcloud_db::Enrolment::Started
        );
        let code = stuffcloud_core::totp::code_at(
            &secret,
            // `at` is 1000 seconds.
            u64::try_from(stuffcloud_core::totp::step_at(1_000)).unwrap(),
        );
        assert!(matches!(
            db.confirm_totp(alice.id, &code, &[], None, None, at)
                .unwrap(),
            stuffcloud_db::Confirmation::Confirmed { .. }
        ));
        assert!(db.has_second_factor(alice.id).unwrap());
        let held = state.accounts().passwords().hold_slots();
        let racing = {
            let state = state.clone();
            tokio::spawn(async move { login(State(state), login_request(OLD)).await })
        };
        waiting_for_a_slot(&state, 1).await;
        let _ended = db.set_password(alice.id, "changed-phc", None, 2).unwrap();
        drop(held);
        let response = racing.await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            db.password_hash(alice.id).unwrap().as_deref(),
            Some("changed-phc")
        );
        // With the password as it is now, the login gets its challenge.
        let _ended = db
            .set_password(
                alice.id,
                &state.accounts().passwords().hash_now(OLD).unwrap(),
                None,
                3,
            )
            .unwrap();
        let again = login(State(state.clone()), login_request(OLD)).await;
        assert_eq!(again.status(), StatusCode::ACCEPTED);
    }

    const CURRENT: &str = "the current long passphrase";
    const NEXT: &str = "the next long passphrase";

    /// A one-slot state with an account whose password is [`CURRENT`], and a session of it.
    fn with_a_session() -> (AppState, Session) {
        let state = one_slot_state();
        let db = state.database();
        let now = state.now_millis();
        let alice = db
            .create_user("alice", UserKind::Person, Role::User, None, now)
            .unwrap();
        let hash = state.accounts().passwords().hash_now(CURRENT).unwrap();
        let _ended = db.set_password(alice.id, &hash, None, now).unwrap();
        let session = db
            .create_session(
                &stuffcloud_db::NewSession {
                    user_id: alice.id,
                    token_hash: token_hash(&Token::from_bytes([1; 32])),
                    csrf_hash: token_hash(&Token::from_bytes([2; 32])),
                    replaces: None,
                    max_per_user: None,
                },
                &state.auth().timeouts,
                now,
            )
            .unwrap();
        (state, session)
    }

    /// Sends a password change of `session`, already past the guard.
    async fn change(state: AppState, session: Session, new: &str) -> Response {
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/v1/account/password")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({"current_password": CURRENT, "new_password": new}).to_string(),
            ))
            .unwrap();
        let _previous = request
            .extensions_mut()
            .insert(Authentication::Session(session));
        change_password(State(state), request).await
    }

    async fn detail_of(response: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["detail"].clone()
    }

    /// #327: a password change that checks the old password while a reset commits does not write its
    /// password over the one the owner just set. The reset ended the session, too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_password_change_racing_a_reset_leaves_the_reset_password() {
        let (state, session) = with_a_session();
        let db = state.database();
        let held = state.accounts().passwords().hold_slots();
        let racing = tokio::spawn(change(state.clone(), session.clone(), NEXT));
        waiting_for_a_slot(&state, 1).await;
        let link = token_hash(&Token::from_bytes([3; 32]));
        let now = state.now_millis();
        let _issued = db
            .issue_password_reset(
                &Login::parse("alice").unwrap(),
                &link,
                None,
                now + RESET_TTL_MS,
                now,
            )
            .unwrap();
        assert!(
            db.redeem_password_reset(&link, "reset-phc", false, now)
                .unwrap()
                .is_some()
        );
        let audit = db.audit_log().unwrap();
        drop(held);
        let response = racing.await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(detail_of(response).await, "the session has ended");
        assert_eq!(
            db.password_hash(session.user.id).unwrap().as_deref(),
            Some("reset-phc")
        );
        assert_eq!(db.audit_log().unwrap(), audit);
        // The password it gave was right when it was checked: no failed attempt.
        assert_eq!(state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
    }

    /// #327: two changes from one session: the session survives the first, so only the comparison of
    /// the password stops the second.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_password_change_racing_another_one_leaves_the_first() {
        let (state, session) = with_a_session();
        let db = state.database();
        let user_id = session.user.id;
        let held = state.accounts().passwords().hold_slots();
        let racing = tokio::spawn(change(state.clone(), session.clone(), NEXT));
        waiting_for_a_slot(&state, 1).await;
        let _ended = db
            .set_password(user_id, "first-phc", Some(session.id), state.now_millis())
            .unwrap();
        let audit = db.audit_log().unwrap();
        drop(held);
        let response = racing.await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(detail_of(response).await, PASSWORD_CHANGED);
        assert_eq!(
            db.password_hash(user_id).unwrap().as_deref(),
            Some("first-phc")
        );
        assert_eq!(db.session_count(user_id).unwrap(), 1);
        assert_eq!(db.audit_log().unwrap(), audit);
        // Without a race the same request goes through.
        let current = state.accounts().passwords().hash_now(CURRENT).unwrap();
        let _ended = db
            .set_password(user_id, &current, Some(session.id), state.now_millis())
            .unwrap();
        let response = change(state.clone(), session, NEXT).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_ne!(
            db.password_hash(user_id).unwrap().as_deref(),
            Some(current.as_str())
        );
    }

    /// #327: a step-up counts only for the password it checked. After a change from the same session
    /// it answers like to a wrong password, is booked like one, and rotates nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_step_up_racing_a_password_change_is_a_wrong_password() {
        let (state, session) = with_a_session();
        let db = state.database();
        let held = state.accounts().passwords().hold_slots();
        let mut request = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/step-up")
            .header("content-type", "application/json")
            .body(Body::from(
                serde_json::json!({"password": CURRENT}).to_string(),
            ))
            .unwrap();
        let _previous = request
            .extensions_mut()
            .insert(Authentication::Session(session.clone()));
        let racing = tokio::spawn(crate::second_factor::step_up(State(state.clone()), request));
        waiting_for_a_slot(&state, 1).await;
        let now = state.now_millis();
        let _ended = db
            .set_password(session.user.id, "changed-phc", Some(session.id), now)
            .unwrap();
        drop(held);
        let response = racing.await.unwrap();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let problem: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(problem["errors"][0]["pointer"], "/password");
        assert_eq!(problem["errors"][0]["detail"], "the password is wrong");
        assert_eq!(state.accounts().throttles().sizes(), [1, 2, 0, 0, 0]);
        // The session has its old token and no step-up.
        let found = db
            .find_session(&session.token_hash, &state.auth().timeouts, now)
            .unwrap();
        let stuffcloud_db::SessionLookup::Active(found) = found else {
            panic!("{found:?}");
        };
        assert_eq!(found.stepped_up_at, None);
    }

    /// #327: a client that hangs up before the answer has used its guess up all the same; one
    /// whose password was right has not guessed, whatever happens to the rest of the request.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cancelled_password_change_is_no_free_guess() {
        let (state, session) = with_a_session();
        // The right password, and then a new one the policy refuses: refunded at the match.
        let refused = change(state.clone(), session.clone(), "short").await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(state.accounts().throttles().sizes(), [0, 0, 0, 0, 0]);
        // Cancelled while its password waits for the check.
        let held = state.accounts().passwords().hold_slots();
        let racing = tokio::spawn(change(state.clone(), session, NEXT));
        waiting_for_a_slot(&state, 1).await;
        racing.abort();
        assert!(racing.await.unwrap_err().is_cancelled());
        // The address, the account's sessions and the account.
        assert_eq!(state.accounts().throttles().sizes(), [1, 2, 0, 0, 0]);
        drop(held);
    }

    #[test]
    fn handlers_refuse_a_request_without_an_account() {
        let parts = Request::new(()).into_parts().0;
        let problem = caller(&parts).unwrap_err();
        assert_eq!(problem.kind(), ProblemKind::Unauthenticated);
    }

    fn parts_from(peer: [u8; 4], headers: &[(&str, &str)]) -> Parts {
        let mut builder = Request::builder();
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let mut parts = builder.body(()).unwrap().into_parts().0;
        let _previous = parts
            .extensions
            .insert(ConnectInfo(SocketAddr::from((peer, 4000))));
        parts
    }

    fn bucket(octets: [u8; 4]) -> Bucket {
        Bucket::of(IpAddr::V4(Ipv4Addr::from(octets)))
    }

    #[test]
    fn the_client_is_the_peer_or_the_forwarded_address() {
        let state = crate::state::tests::state();
        let parts = Request::builder()
            .header("x-forwarded-for", "203.0.113.9")
            .body(())
            .unwrap()
            .into_parts()
            .0;
        assert_eq!(
            client_of(&state, &parts),
            Client {
                bucket: bucket([0, 0, 0, 0]),
                exemptions: true
            }
        );
        let public = parts_from([192, 0, 2, 4], &[("x-forwarded-for", "203.0.113.9")]);
        assert_eq!(
            client_of(&state, &public),
            Client {
                bucket: bucket([192, 0, 2, 4]),
                exemptions: true
            }
        );
        // Nothing to warn about: the sampler still lets its first line through.
        assert_eq!(state.accounts().proxy_warning.admit(), Some(0));
    }

    #[test]
    fn an_unlisted_proxy_gets_no_exemptions_and_a_warning() {
        let state = crate::state::tests::state();
        let quiet = parts_from([172, 18, 0, 3], &[]);
        assert_eq!(
            client_of(&state, &quiet),
            Client {
                bucket: bucket([172, 18, 0, 3]),
                exemptions: false
            }
        );
        // Without forwarding headers there is nothing to warn about yet.
        assert_eq!(state.accounts().proxy_warning.admit(), Some(0));
        let state = crate::state::tests::state();
        let forwarded = parts_from([127, 0, 0, 1], &[("x-forwarded-for", "203.0.113.9")]);
        assert_eq!(
            client_of(&state, &forwarded),
            Client {
                bucket: bucket([127, 0, 0, 1]),
                exemptions: false
            }
        );
        // The warning took the sampler's line.
        assert_eq!(state.accounts().proxy_warning.admit(), None);
        let state = crate::state::tests::state();
        let rfc7239 = parts_from([10, 0, 0, 2], &[("forwarded", "for=203.0.113.9")]);
        assert!(!client_of(&state, &rfc7239).exemptions);
        assert_eq!(state.accounts().proxy_warning.admit(), None);
        assert_eq!(PROXY_WARNING_INTERVAL.as_secs(), 3600);
    }

    #[test]
    fn a_listed_proxy_forwards_the_client_with_exemptions() {
        let state = crate::state::tests::state_with_proxies("172.16.0.0/12");
        let forwarded = parts_from([172, 18, 0, 3], &[("x-forwarded-for", "203.0.113.9")]);
        assert_eq!(
            client_of(&state, &forwarded),
            Client {
                bucket: bucket([203, 0, 113, 9]),
                exemptions: true
            }
        );
        assert_eq!(state.accounts().proxy_warning.admit(), Some(0));
    }

    /// #327: a listed proxy that names no client, or has an unlisted one in front of it, stands for
    /// everyone behind it: no exemptions and a warning, with or without forwarding headers.
    #[test]
    fn a_listed_proxy_that_names_no_client_gets_no_exemptions_and_a_warning() {
        type Case = (&'static [(&'static str, &'static str)], [u8; 4]);
        let cases: [Case; 4] = [
            (&[], [172, 18, 0, 2]),
            (&[("forwarded", "for=203.0.113.9")], [172, 18, 0, 2]),
            (&[("x-forwarded-for", "unknown")], [172, 18, 0, 2]),
            (
                &[("x-forwarded-for", "203.0.113.9, 198.51.100.7")],
                [198, 51, 100, 7],
            ),
        ];
        for (headers, shared) in cases {
            let state = crate::state::tests::state_with_proxies("172.18.0.2");
            assert_eq!(
                client_of(&state, &parts_from([172, 18, 0, 2], headers)),
                Client {
                    bucket: bucket(shared),
                    exemptions: false
                },
                "{headers:?}"
            );
            assert_eq!(state.accounts().proxy_warning.admit(), None, "{headers:?}");
        }
        // A forwarding peer off the list, with a public address.
        let state = crate::state::tests::state_with_proxies("172.18.0.2");
        let public = parts_from([192, 0, 2, 4], &[("x-forwarded-for", "203.0.113.9")]);
        assert_eq!(
            client_of(&state, &public),
            Client {
                bucket: bucket([192, 0, 2, 4]),
                exemptions: false
            }
        );
        assert_eq!(state.accounts().proxy_warning.admit(), None);
    }

    /// #307: a list that misses the proxy's current address: the local peer that forwards is an
    /// unlisted proxy (no exemptions, a warning); a local peer without forwarding headers is a
    /// client on the local network.
    #[test]
    fn a_proxy_missing_from_the_list_gets_no_exemptions_and_a_warning() {
        let state = crate::state::tests::state_with_proxies("172.18.0.2");
        let moved = parts_from([172, 18, 0, 3], &[("x-forwarded-for", "203.0.113.9")]);
        assert_eq!(
            client_of(&state, &moved),
            Client {
                bucket: bucket([172, 18, 0, 3]),
                exemptions: false
            }
        );
        assert_eq!(state.accounts().proxy_warning.admit(), None);
        let state = crate::state::tests::state_with_proxies("172.18.0.2");
        let rfc7239 = parts_from([172, 18, 0, 3], &[("forwarded", "for=203.0.113.9")]);
        assert!(!client_of(&state, &rfc7239).exemptions);
        assert_eq!(state.accounts().proxy_warning.admit(), None);
        let state = crate::state::tests::state_with_proxies("172.18.0.2");
        let local = parts_from([172, 18, 0, 3], &[]);
        assert_eq!(
            client_of(&state, &local),
            Client {
                bucket: bucket([172, 18, 0, 3]),
                exemptions: true
            }
        );
        assert_eq!(state.accounts().proxy_warning.admit(), Some(0));
    }
}
