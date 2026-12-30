//! The routes of passkeys (A-04, ADR 0031): the ceremonies, which need a browser, and the
//! passkeys of the caller as resources.
//!
//! **What a passkey proves.** User verification is always required, so a passkey stands for the
//! device and for the PIN, fingerprint or face of the person: two factors. A login with one
//! needs no password and no code. The same routes serve as the second step after a password (the
//! `challenge` of the 202 answer goes into the options), and a step-up with a passkey needs no
//! password. The session is as fresh afterwards as after any login or step-up.
//!
//! **Nothing tells whether an account exists.** A login names nobody: its options are the same for
//! every caller. The passkeys of an account are listed only for the holder of its password step.
//! Every failed login is the same `401`. A credential id that is stored takes a little longer
//! to refuse (its signature is checked) than one that is not; an id is at least 16 random bytes
//! and names no account, so whoever can ask about one holds the passkey.
//!
//! **Throttles.** A failed answer counts for the client address like a wrong password. It does not
//! count for the account: there is nothing to guess, and a count would let a stranger hold the
//! owner out. For the same reason a passkey works while the wrong passwords or codes of others
//! have paused the rest. A failed step-up counts for the sessions of the account (ADR 0027).
//! Starting a ceremony costs nothing and writes nothing; the number of open ones is bounded
//! ([`crate::ceremonies`]).
//!
//! **Audit** (ADR 0039). A refused login is a `login.failed` of the account that is known: that of the
//! passkey. After the right password it is a `login.second_factor_passkey_failed` that nothing holds back,
//! and the password step ends with the fifth (ADR 0041). A refused step-up or registration is an
//! `access.denied` of the session's account (`Attempt`), a counter that went back a
//! `passkey.counter_regressed`. Each of the others comes at most once a minute per account, the counter per
//! passkey; the metrics count all.

use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::ETAG;
use axum::http::request::Parts;
use axum::http::{HeaderValue, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::field::FieldErrorCode;
use stuffcloud_core::passkey::{
    CEREMONY_TTL_MS, CHALLENGE_BYTES, MAX_PASSKEYS_PER_ACCOUNT, PasskeyAssertionRequest, PasskeyId,
    PasskeyLoginOptionsRequest, PasskeyName, PasskeyRegistrationRequest, PasskeySpec,
    SignedCredential, USER_HANDLE_BYTES, known_transports,
};
use stuffcloud_core::second_factor::step_up_expires_at;
use stuffcloud_core::token::Token;
use stuffcloud_db::{
    NewPasskey, Passkey, PasskeyAddition, PasskeyUse, PasskeyUseOutcome, Session, TokenHash, User,
    WriteContext, token_hash,
};
use stuffcloud_passkey::{Handle, Known, Refusal, decode};
use utoipa::ToSchema;

use crate::access::{Attempt, audit_attempt, audit_counter};
use crate::accounts::{
    audit_failed_login, client_of, field, logged_in_response, or_refund, parse_body, throttled,
};
use crate::auth::{
    Authentication, IssuedTokens, new_session, new_token, note_rejection, session_ended,
    set_rotated_cookies,
};
use crate::ceremonies::{Ceremony, Purpose, Starter};
use crate::passkeys::{
    self, CreationOptions, PasskeyDocument, PasskeyList, PasskeyWritten, RequestOptions, Site,
    creation_options, request_options,
};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    parse_document, preconditions, read_body, require_json, rfc3339, write_query,
};
use crate::second_factor::{
    RecoveryCodes, StepUpState, browser_identity, identity, new_recovery_set, random, show_codes,
};
use crate::sessions::SessionState;
use crate::state::AppState;
use crate::throttle::{Reservation, account_key, id_key};

/// The caller's passkeys below `/api/v1`; a `POST` finishes a registration.
pub const PASSKEYS_PATH: &str = "/account/passkeys";
/// The start of a registration below `/api/v1`.
pub const PASSKEY_OPTIONS_PATH: &str = "/account/passkeys/options";
/// One of the caller's passkeys below `/api/v1`.
pub const PASSKEY_PATH: &str = "/account/passkeys/{id}";
/// The end of a login below `/api/v1`.
pub const PASSKEY_LOGIN_PATH: &str = "/auth/passkey";
/// The start of a login below `/api/v1`.
pub const PASSKEY_LOGIN_OPTIONS_PATH: &str = "/auth/passkey/options";
/// The end of a step-up below `/api/v1`.
pub const PASSKEY_STEP_UP_PATH: &str = "/auth/step-up/passkey";
/// The start of a step-up below `/api/v1`.
pub const PASSKEY_STEP_UP_OPTIONS_PATH: &str = "/auth/step-up/passkey/options";

/// The detail of every failed login with a passkey, whatever the reason.
pub const INVALID_PASSKEY: &str =
    "the passkey was not accepted or the sign-in has expired; try again";

/// Metric label of a passkey answer that was refused (a login, a step-up or a registration).
pub const REASON_PASSKEY_FAILED: &str = "passkey_failed";
/// Metric label of a right signature whose counter did not grow: a cloned authenticator.
pub const REASON_PASSKEY_COUNTER: &str = "passkey_counter_regressed";
/// Metric label of a new passkey that is registered already.
pub const REASON_PASSKEY_EXISTS: &str = "passkey_exists";

/// The options of a registration.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyRegistrationOptions {
    /// Send it with the answer of the browser. It works once.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub ceremony: String,
    /// When the ceremony ends (RFC 3339, UTC).
    pub expires_at: String,
    /// For `navigator.credentials.create()`.
    pub public_key: CreationOptions,
}

/// Leaves the ceremony token out.
impl fmt::Debug for PasskeyRegistrationOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyRegistrationOptions")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The options of a login or a step-up.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyRequestOptions {
    /// Send it with the answer of the browser. It works once.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub ceremony: String,
    /// When the ceremony ends (RFC 3339, UTC).
    pub expires_at: String,
    /// For `navigator.credentials.get()`.
    pub public_key: RequestOptions,
}

/// Leaves the ceremony token out.
impl fmt::Debug for PasskeyRequestOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyRequestOptions")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// `POST /api/v1/account/passkeys`: the new passkey and the new CSRF token of the session.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct PasskeyAdded {
    /// The passkey.
    pub passkey: PasskeyDocument,
    /// Send this in the `X-CSRF-Token` header of every write from now on; the matching cookie
    /// is set by this answer. The CSRF token of the request no longer works.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub csrf_token: String,
    /// The recovery codes, shown now, once: only when the passkey is the first second factor of
    /// the account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_codes: Option<RecoveryCodes>,
}

/// Leaves the CSRF token out.
impl fmt::Debug for PasskeyAdded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasskeyAdded")
            .field("passkey", &self.passkey)
            .field("recovery_codes", &self.recovery_codes)
            .finish_non_exhaustive()
    }
}

/// The hash a ceremony or challenge token of a validated request is looked up by.
fn hash_of(text: &str) -> Result<TokenHash, Problem> {
    Token::parse(text.as_bytes())
        .map(|token| token_hash(&token))
        .map_err(|error| Problem::internal(&error))
}

/// The stored passkey as the verifier takes it.
fn known(passkey: &Passkey) -> Known {
    Known {
        credential_id: passkey.credential_id.clone(),
        public_key: passkey.public_key.clone(),
        counter: passkey.sign_count,
        backup_eligible: passkey.backup_eligible,
        user_handle: passkey.user_handle.clone(),
    }
}

/// The passkeys of an account and the ids of its sessions.
async fn passkeys_and_sessions(
    state: &AppState,
    user_id: i64,
) -> Result<(Vec<Passkey>, Vec<i64>), Problem> {
    state
        .db(move |db| Ok((db.passkeys(user_id)?, db.session_ids(user_id)?)))
        .await
}

/// Who starts or answers a ceremony.
const fn starter_of(user: &User, session: &Session) -> Starter {
    Starter {
        user_id: user.id,
        session_id: session.id,
    }
}

/// Why the signature of a ceremony was not accepted.
enum Unaccepted {
    /// No passkey of this relying party (and of the expected account) has the credential id.
    Unknown,
    /// The signature was refused.
    Refused(Box<Passkey>, Refusal),
}

impl Unaccepted {
    /// Whether only the counter was wrong, which has an audit row of its own.
    fn is_counter(&self) -> bool {
        matches!(self, Self::Refused(_, Refusal::Counter))
    }
}

/// Finds the passkey that signed and checks the signature. `expected` is the account the ceremony
/// was started for, `None` for a login without a name.
async fn check_signature(
    state: &AppState,
    site: &Site,
    challenge: &[u8; CHALLENGE_BYTES],
    expected: Option<i64>,
    answer: &SignedCredential,
) -> Result<Result<(Passkey, PasskeyUse), Unaccepted>, Problem> {
    // A text that is not the canonical form of any bytes is an id nobody has.
    let credential_id = decode(&answer.id).unwrap_or_default();
    let found = state
        .db(move |db| db.passkey_by_credential(&credential_id))
        .await?
        .filter(|passkey| passkey.rp_id == site.party.id())
        .filter(|passkey| expected.is_none_or(|user_id| passkey.user_id == user_id));
    let Some(passkey) = found else {
        return Ok(Err(Unaccepted::Unknown));
    };
    let handle = if expected.is_none() {
        Handle::Required
    } else {
        Handle::Optional
    };
    Ok(
        match site
            .verifier
            .verify(challenge, handle, answer, &known(&passkey))
        {
            Ok(signed) => {
                let used = PasskeyUse {
                    passkey_id: passkey.id,
                    user_id: passkey.user_id,
                    sign_count: signed.counter,
                    backed_up: signed.backed_up,
                };
                Ok((passkey, used))
            }
            Err(refusal) => Err(Unaccepted::Refused(Box::new(passkey), refusal)),
        },
    )
}

/// Counts a refused answer. A signature that is right except for its counter is a security event
/// of the account of its own: somebody else may have a copy of the key.
async fn note_unaccepted(state: &AppState, unaccepted: &Unaccepted, method: &str) {
    let Unaccepted::Refused(passkey, refusal) = unaccepted else {
        note_rejection(state, REASON_PASSKEY_FAILED, method);
        return;
    };
    tracing::info!(
        target: "stuffcloud::security",
        reason = refusal.code(),
        "the answer of a passkey was refused"
    );
    if !unaccepted.is_counter() {
        note_rejection(state, REASON_PASSKEY_FAILED, method);
        return;
    }
    note_rejection(state, REASON_PASSKEY_COUNTER, method);
    audit_counter(state, passkey.user_id, passkey.id).await;
}

fn invalid_passkey() -> Problem {
    Problem::with_detail(ProblemKind::InvalidCredentials, INVALID_PASSKEY)
}

async fn login_options_inner(
    state: &AppState,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: PasskeyLoginOptionsRequest = parse_body(&parts, body).await?;
    let site = state.passkeys().site()?;
    let client = client_of(state, &parts);
    let now = state.now_millis();
    let (purpose, allowed) = match &form.challenge {
        None => (Purpose::Login, Vec::new()),
        Some(challenge) => {
            let method = parts.method.as_str();
            let challenge = hash_of(challenge)?;
            let reservation = state
                .accounts()
                .throttles()
                .reserve_client(client.bucket, now)
                .map_err(|wait| throttled(state, wait, method))?;
            let found = state
                .db(move |db| {
                    db.challenge_owner(&challenge, now)?
                        .map(|user_id| Ok((user_id, db.passkeys(user_id)?)))
                        .transpose()
                })
                .await;
            let (reservation, found) = or_refund(reservation, found)?;
            let Some((user_id, passkeys)) = found else {
                reservation.failed(now);
                note_rejection(state, REASON_PASSKEY_FAILED, method);
                return Err(invalid_passkey());
            };
            reservation.refund();
            (Purpose::SecondStep { user_id, challenge }, passkeys)
        }
    };
    let ceremony = Ceremony {
        challenge: random()?,
        purpose,
    };
    let token = new_token()?;
    let answer = PasskeyRequestOptions {
        ceremony: token.to_hex(),
        expires_at: rfc3339(now.saturating_add(CEREMONY_TTL_MS))?,
        public_key: request_options(&site.party, &ceremony.challenge, &allowed),
    };
    state
        .passkeys()
        .ceremonies()
        .open_login(token_hash(&token), client.bucket, ceremony, now);
    Ok(Json(answer).into_response())
}

/// `POST /api/v1/auth/passkey/options`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/passkey/options",
    tag = "auth",
    operation_id = "beginPasskeyLogin",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PasskeyLoginOptionsRequest, description = "`{}` for a login with a passkey alone; the challenge of the password step when the passkey is its second step"),
    responses(
        (status = 200, description = "The options for navigator.credentials.get(). Without a challenge they are the same for everybody and list no passkey", body = PasskeyRequestOptions),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The challenge of the password step is unknown, used up or expired", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The app address cannot have passkeys (passkeys-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the challenge is not a token", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts (only with a challenge); see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn begin_passkey_login(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    login_options_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Books a refused login with a passkey: against the client address, and in the audit log of the account
/// if one is known. After the right password (`password_step`) the row is one that nothing holds back,
/// and it counts against the password step, which ends with the fifth, so the rows are bounded
/// (ADR 0041). Otherwise it is the `login.failed` of every wrong login, at most once a minute.
async fn book_refused_login(
    state: &AppState,
    reservation: Reservation<'_>,
    account: Option<i64>,
    password_step: Option<TokenHash>,
    now: i64,
) -> Result<(), Problem> {
    let recorded = match (account, password_step) {
        (Some(user_id), Some(challenge)) => {
            state
                .db(move |db| db.refuse_second_passkey(user_id, &challenge, now))
                .await
        }
        _ => Ok(false),
    };
    let (reservation, recorded) = or_refund(reservation, recorded)?;
    reservation.failed(now);
    if let Some(user_id) = account.filter(|_known| !recorded) {
        audit_failed_login(state, user_id);
    }
    Ok(())
}

async fn login_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: PasskeyAssertionRequest = parse_body(&parts, body).await?;
    let site = state.passkeys().site()?;
    let method = parts.method.as_str();
    let client = client_of(state, &parts);
    let now = state.now_millis();
    let token = hash_of(&form.ceremony)?;
    let reservation = state
        .accounts()
        .throttles()
        .reserve_client(client.bucket, now)
        .map_err(|wait| throttled(state, wait, method))?
        .with_exemptions(client.exemptions);
    let ceremony = state.passkeys().ceremonies().take_login(&token, now);
    let Some(ceremony) = ceremony else {
        reservation.failed(now);
        note_rejection(state, REASON_PASSKEY_FAILED, method);
        return Err(invalid_passkey());
    };
    let (expected, challenge) = match ceremony.purpose {
        Purpose::SecondStep { user_id, challenge } => (Some(user_id), Some(challenge)),
        _ => (None, None),
    };
    let checked =
        check_signature(state, site, &ceremony.challenge, expected, &form.credential).await;
    let (reservation, checked) = or_refund(reservation, checked)?;
    let (passkey, used) = match checked {
        Ok(checked) => checked,
        Err(unaccepted) => {
            // As the second step, the account of the challenge: somebody has its password. An unknown
            // passkey alone names nobody, and that somebody holds the id of another account's passkey
            // says nothing about that account (#375).
            let account = match &unaccepted {
                Unaccepted::Refused(passkey, _refusal) => Some(passkey.user_id),
                Unaccepted::Unknown => expected,
            };
            note_unaccepted(state, &unaccepted, method).await;
            book_refused_login(state, reservation, account, challenge, now).await?;
            return Err(invalid_passkey());
        }
    };
    // As in the second step with a code: nothing is left to fail once the use is written (#305).
    let user_id = passkey.user_id;
    let profile = state.db(move |db| db.profile(user_id)).await;
    let (reservation, profile) = or_refund(reservation, profile)?;
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let new = new_session(state, &parts, user_id, &tokens);
    let timeouts = state.auth().timeouts;
    let outcome = state
        .db(move |db| db.complete_passkey_login(&used, challenge.as_ref(), &new, &timeouts, now))
        .await;
    let (mut reservation, outcome) = or_refund(reservation, outcome)?;
    match outcome {
        PasskeyUseOutcome::Accepted(session) => {
            // As after any login: the address is known for the account and for the names the person
            // may type, and their failures are forgotten.
            reservation.remember(id_key(user_id));
            if let Some(profile) = profile {
                for typed in std::iter::once(&profile.user.login).chain(profile.email.as_ref()) {
                    reservation.remember(account_key(typed));
                }
            }
            reservation.succeeded(now);
            logged_in_response(state, StatusCode::OK, &session, &tokens, None)
        }
        PasskeyUseOutcome::CounterRegressed => {
            note_rejection(state, REASON_PASSKEY_COUNTER, method);
            reservation.failed(now);
            // After the password the row and the count are in the transaction that refused it.
            if challenge.is_none() {
                audit_failed_login(state, user_id);
            }
            Err(invalid_passkey())
        }
        // The last one is of step-ups only.
        PasskeyUseOutcome::Gone
        | PasskeyUseOutcome::ChallengeOver
        | PasskeyUseOutcome::NoSession => {
            note_rejection(state, REASON_PASSKEY_FAILED, method);
            book_refused_login(state, reservation, Some(user_id), challenge, now).await?;
            Err(invalid_passkey())
        }
    }
}

/// `POST /api/v1/auth/passkey`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/passkey",
    tag = "auth",
    operation_id = "loginPasskey",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PasskeyAssertionRequest, description = "The ceremony of the options and what navigator.credentials.get() returned"),
    responses(
        (status = 200, description = "Logged in, no further step: the new session and its CSRF token (sets both cookies; the previous session of the browser has ended)", body = SessionState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The passkey is unknown or was refused, or the ceremony is unknown, answered or expired: the same answer for all of them. Start again with new options", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The app address cannot have passkeys (passkeys-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the shape of the credential", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn login_passkey(State(state): State<AppState>, request: Request<Body>) -> Response {
    login_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn step_up_options_inner(
    state: &AppState,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    state.still_admits(&Authentication::of(&parts)).await?;
    let site = state.passkeys().site()?;
    let user_id = user.id;
    let (stored, live) = passkeys_and_sessions(state, user_id).await?;
    let now = state.now_millis();
    let ceremony = Ceremony {
        challenge: random()?,
        purpose: Purpose::StepUp,
    };
    let token = new_token()?;
    let answer = PasskeyRequestOptions {
        ceremony: token.to_hex(),
        expires_at: rfc3339(now.saturating_add(CEREMONY_TTL_MS))?,
        public_key: request_options(&site.party, &ceremony.challenge, &stored),
    };
    if answer.public_key.allow_credentials.is_empty() {
        return Err(Problem::with_detail(
            ProblemKind::Conflict,
            "the account has no passkey that works at this address; confirm the password with POST /api/v1/auth/step-up",
        ));
    }
    state.passkeys().ceremonies().open_in_session(
        token_hash(&token),
        starter_of(&user, &session),
        &live,
        ceremony,
        now,
    );
    Ok(Json(answer).into_response())
}

/// `POST /api/v1/auth/step-up/passkey/options`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/step-up/passkey/options",
    tag = "auth",
    operation_id = "beginPasskeyStepUp",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "The options for navigator.credentials.get(), with the passkeys of the account", body = PasskeyRequestOptions),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account has no passkey that works at this address, or the app address cannot have passkeys (passkeys-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn begin_passkey_step_up(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    step_up_options_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The refusal of a step-up or a registration: the browser has to start again.
fn refused_in_session() -> Problem {
    field(
        "credential",
        FieldErrorCode::InvalidValue,
        "the passkey was not accepted or the ceremony has expired; start again with new options",
    )
}

async fn step_up_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let form: PasskeyAssertionRequest = parse_body(&parts, body).await?;
    let site = state.passkeys().site()?;
    let method = parts.method.as_str();
    let client = client_of(state, &parts);
    let token = hash_of(&form.ceremony)?;
    let now = state.now_millis();
    let attempt = state
        .accounts()
        .throttles()
        .reserve_in_session(client.bucket, user.id, now)
        .map_err(|wait| throttled(state, wait, method))?
        .unchecked();
    // A request held open across "log out everywhere" is no attempt any more (#342), and until the
    // ceremony is taken a hang-up gives the place back (#354).
    let caller = Authentication::of(&parts);
    state.still_admits(&caller).await?;
    let reservation = attempt.checking();
    let challenge =
        state
            .passkeys()
            .ceremonies()
            .take_step_up(&token, starter_of(&user, &session), now);
    let Some(challenge) = challenge else {
        reservation.failed(now);
        note_rejection(state, REASON_PASSKEY_FAILED, method);
        audit_attempt(state, user.id, Attempt::StepUpPasskey).await;
        return Err(refused_in_session());
    };
    let checked = check_signature(state, site, &challenge, Some(user.id), &form.credential).await;
    let (reservation, checked) = or_refund(reservation, checked)?;
    let signed = match checked {
        Ok((_passkey, signed)) => signed,
        Err(unaccepted) => {
            reservation.failed(now);
            note_unaccepted(state, &unaccepted, method).await;
            if !unaccepted.is_counter() {
                audit_attempt(state, user.id, Attempt::StepUpPasskey).await;
            }
            return Err(refused_in_session());
        }
    };
    // Nothing may fail once the rotation is committed (#305).
    let (reservation, expires_at) = or_refund(reservation, rfc3339(step_up_expires_at(now)))?;
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let rotation = tokens.rotation();
    let session_id = session.id;
    let outcome = state
        .db_as(&caller, move |db| {
            db.step_up_with_passkey(session_id, &signed, &rotation, now)
        })
        .await;
    let (reservation, outcome) = or_refund(reservation, outcome)?;
    match outcome {
        PasskeyUseOutcome::Accepted(()) => {
            reservation.succeeded(now);
            let mut response = Json(StepUpState {
                expires_at,
                csrf_token: tokens.csrf.to_hex(),
                recovery_codes_remaining: None,
            })
            .into_response();
            set_rotated_cookies(state, &mut response, &session, &tokens);
            Ok(response)
        }
        PasskeyUseOutcome::NoSession => {
            reservation.refund();
            Err(session_ended())
        }
        PasskeyUseOutcome::CounterRegressed => {
            reservation.failed(now);
            note_rejection(state, REASON_PASSKEY_COUNTER, method);
            Err(refused_in_session())
        }
        // The second one is of logins only.
        PasskeyUseOutcome::Gone | PasskeyUseOutcome::ChallengeOver => {
            reservation.failed(now);
            note_rejection(state, REASON_PASSKEY_FAILED, method);
            audit_attempt(state, user.id, Attempt::StepUpPasskey).await;
            Err(refused_in_session())
        }
    }
}

/// `POST /api/v1/auth/step-up/passkey`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/step-up/passkey",
    tag = "auth",
    operation_id = "stepUpPasskey",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PasskeyAssertionRequest, description = "The ceremony of the options and what navigator.credentials.get() returned"),
    responses(
        (status = 200, description = "The session counts as freshly authenticated until `expires_at`, and it got new tokens (both cookies are set, the new CSRF token is in the body; the old session token and CSRF token are dead). No password and no code is needed", body = StepUpState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The app address cannot have passkeys (passkeys-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the shape of the credential, or a passkey that was refused or a ceremony that is unknown, answered or expired (field `credential`)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn step_up_passkey(State(state): State<AppState>, request: Request<Body>) -> Response {
    step_up_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The refusal of one passkey more than an account may have.
fn limit_reached() -> Problem {
    Problem::with_detail(
        ProblemKind::LimitReached,
        format!("an account has at most {MAX_PASSKEYS_PER_ACCOUNT} passkeys; remove one first"),
    )
}

/// The user handle of an account: the one its passkeys have, or a new random one.
fn handle_for(stored: &[Passkey]) -> Result<[u8; USER_HANDLE_BYTES], Problem> {
    match stored.first() {
        Some(passkey) => passkey
            .user_handle
            .as_slice()
            .try_into()
            .map_err(|_length| Problem::internal(&"a stored user handle is not 64 bytes")),
        None => random(),
    }
}

async fn registration_options_inner(
    state: &AppState,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    state.still_admits(&Authentication::of(&parts)).await?;
    let site = state.passkeys().site()?;
    let user_id = user.id;
    // The store would refuse the passkey; nobody has to make one first to learn that.
    if state
        .db(move |db| db.provider_access(user_id))
        .await?
        .is_some()
    {
        return Err(Problem::provider_only());
    }
    let (stored, live) = passkeys_and_sessions(state, user_id).await?;
    if stored.len() >= MAX_PASSKEYS_PER_ACCOUNT {
        return Err(limit_reached());
    }
    let now = state.now_millis();
    let user_handle = handle_for(&stored)?;
    let ceremony = Ceremony {
        challenge: random()?,
        purpose: Purpose::Registration { user_handle },
    };
    let token = new_token()?;
    let answer = PasskeyRegistrationOptions {
        ceremony: token.to_hex(),
        expires_at: rfc3339(now.saturating_add(CEREMONY_TTL_MS))?,
        public_key: creation_options(
            &site.party,
            &user.login,
            &user_handle,
            &ceremony.challenge,
            &stored,
        ),
    };
    state.passkeys().ceremonies().open_in_session(
        token_hash(&token),
        starter_of(&user, &session),
        &live,
        ceremony,
        now,
    );
    Ok(Json(answer).into_response())
}

/// `POST /api/v1/account/passkeys/options`.
#[utoipa::path(
    post,
    path = "/api/v1/account/passkeys/options",
    tag = "account",
    operation_id = "beginPasskeyRegistration",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "The options for navigator.credentials.create(). Only this session can finish the ceremony, once, within five minutes", body = PasskeyRegistrationOptions),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account has the most passkeys it may (limit-reached), it logs in through the sign-in provider only (provider-only), or the app address cannot have passkeys (passkeys-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn begin_passkey_registration(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    registration_options_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// The checked answer of a registration as the database takes it.
fn new_passkey(
    site: &Site,
    user_id: i64,
    ceremony: Option<([u8; CHALLENGE_BYTES], [u8; USER_HANDLE_BYTES])>,
    form: &PasskeyRegistrationRequest,
) -> Result<NewPasskey, Problem> {
    let (challenge, user_handle) = ceremony.ok_or_else(refused_in_session)?;
    let made = site
        .verifier
        .register(&challenge, &user_handle, &form.credential)
        .map_err(|refusal| {
            tracing::info!(
                target: "stuffcloud::security",
                reason = refusal.code(),
                "a new passkey was refused"
            );
            refused_in_session()
        })?;
    Ok(NewPasskey {
        user_id,
        public_id: PasskeyId::from_bytes(random()?),
        credential_id: made.credential_id,
        public_key: made.public_key,
        user_handle: user_handle.to_vec(),
        rp_id: site.party.id().to_owned(),
        name: PasskeyName::parse(&form.name).map_err(|error| Problem::internal(&error))?,
        sign_count: made.counter,
        backup_eligible: made.backup_eligible,
        backed_up: made.backed_up,
        transports: known_transports(&form.credential.response.transports),
    })
}

async fn register_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let form: PasskeyRegistrationRequest = parse_body(&parts, body).await?;
    let site = state.passkeys().site()?;
    let caller = Authentication::of(&parts);
    state.still_admits(&caller).await?;
    let now = state.now_millis();
    let token = hash_of(&form.ceremony)?;
    let ceremony =
        state
            .passkeys()
            .ceremonies()
            .take_registration(&token, starter_of(&user, &session), now);
    let method = parts.method.as_str();
    let new = match new_passkey(site, user.id, ceremony, &form) {
        Ok(new) => new,
        Err(problem) => {
            note_rejection(state, REASON_PASSKEY_FAILED, method);
            audit_attempt(state, user.id, Attempt::NewPasskey).await;
            return Err(problem);
        }
    };
    let (codes, entries) = new_recovery_set()?;
    let shown = show_codes(&codes, now)?;
    let tokens = IssuedTokens::generate()?;
    let rotation = tokens.rotation();
    let session_id = session.id;
    let added = state
        .db_as(&caller, move |db| {
            db.add_passkey(&new, &entries, session_id, &rotation, now)
        })
        .await?;
    match added {
        PasskeyAddition::Added {
            passkey,
            recovery_codes,
        } => {
            let body = PasskeyAdded {
                passkey: passkeys::document(&passkey, Some(site.party.id()))?,
                csrf_token: tokens.csrf.to_hex(),
                recovery_codes: recovery_codes.then_some(shown),
            };
            let etag = body.passkey.meta.etag.clone();
            let mut response = with_etag(StatusCode::CREATED, body, &etag);
            set_rotated_cookies(state, &mut response, &session, &tokens);
            Ok(response)
        }
        PasskeyAddition::Exists => {
            note_rejection(state, REASON_PASSKEY_EXISTS, method);
            audit_attempt(state, user.id, Attempt::ExistingPasskey).await;
            Err(Problem::with_detail(
                ProblemKind::Conflict,
                "this passkey is registered already",
            ))
        }
        PasskeyAddition::LimitReached => Err(limit_reached()),
        PasskeyAddition::NoSession => Err(session_ended()),
    }
}

/// `POST /api/v1/account/passkeys`.
#[utoipa::path(
    post,
    path = "/api/v1/account/passkeys",
    tag = "account",
    operation_id = "addPasskey",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PasskeyRegistrationRequest, description = "The ceremony of the options, a name, and what navigator.credentials.create() returned"),
    responses(
        (status = 201, description = "Added. From now on the password alone does not log in. Every other session of the account has ended, and this session got new tokens (both cookies are set, the new CSRF token is in the body). `recovery_codes` are shown now, once, when it is the first second factor of the account", body = PasskeyAdded,
            headers(("ETag" = String, description = "Strong entity tag of the passkey"))),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The passkey is registered already, the account has the most it may (limit-reached), it logs in through the sign-in provider only (provider-only), or the app address cannot have passkeys (passkeys-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the name, the shape of the credential, or a passkey that was refused or a ceremony that is unknown, answered, expired or of another session (field `credential`)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn add_passkey(State(state): State<AppState>, request: Request<Body>) -> Response {
    register_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// A JSON answer with an `ETag` header.
fn with_etag(status: StatusCode, body: impl Serialize, etag: &str) -> Response {
    let mut response = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(etag) {
        let _previous = response.headers_mut().insert(ETAG, value);
    }
    response
}

/// Runs an operation on the passkeys of the caller, on the blocking pool; a write only while its
/// session or token still holds.
async fn on_own<T, F>(state: &AppState, parts: &Parts, operation: F) -> Result<T, Problem>
where
    T: Send + 'static,
    F: FnOnce(&stuffcloud_db::Database, &User, Option<&str>) -> Result<T, Problem> + Send + 'static,
{
    let (user, _session) = identity(parts)?;
    let rp_id = state.passkeys().rp_id().map(str::to_owned);
    state
        .db_as(&Authentication::of(parts), move |db| {
            Ok(operation(db, &user, rp_id.as_deref()))
        })
        .await?
}

/// The write context of a request.
fn write_context(state: &AppState, parts: &Parts) -> Result<WriteContext, Problem> {
    Ok(WriteContext {
        now: state.now_millis(),
        actor: Authentication::of(parts).actor(),
        dry_run: write_query(parts)?.dry_run,
    })
}

/// `GET /api/v1/account/passkeys`.
#[utoipa::path(
    get,
    path = "/api/v1/account/passkeys",
    tag = "account",
    operation_id = "listPasskeys",
    responses(
        (status = 200, description = "The caller's passkeys, oldest first (never a key)", body = PasskeyList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_passkeys(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    match on_own(&state, &parts, passkeys::list).await {
        Ok(list) => Json(list).into_response(),
        Err(problem) => problem.into_response(),
    }
}

/// `GET /api/v1/account/passkeys/{id}`.
#[utoipa::path(
    get,
    path = "/api/v1/account/passkeys/{id}",
    tag = "account",
    operation_id = "getPasskey",
    params(("id" = String, Path, description = "The passkey's id")),
    responses(
        (status = 200, description = "The passkey (never its key)", body = PasskeyDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The account has no passkey with this id", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_passkey(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    match on_own(&state, &parts, move |db, user, rp_id| {
        passkeys::read(db, user, &id, rp_id)
    })
    .await
    {
        Ok(document) => {
            let etag = document.meta.etag.clone();
            with_etag(StatusCode::OK, document, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_inner(
    state: &AppState,
    id: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(&parts, body).await?;
    let spec: PasskeySpec = parse_document(&bytes)?;
    let written = on_own(state, &parts, move |db, user, rp_id| {
        passkeys::rename(db, user, &id, &spec, &preconditions, &ctx, rp_id)
    })
    .await?;
    let etag = written
        .resource
        .as_ref()
        .map(|passkey| passkey.meta.etag.clone())
        .unwrap_or_default();
    Ok(with_etag(StatusCode::OK, written, &etag))
}

/// `PUT /api/v1/account/passkeys/{id}`.
#[utoipa::path(
    put,
    path = "/api/v1/account/passkeys/{id}",
    tag = "account",
    operation_id = "putPasskey",
    params(
        ("id" = String, Path, description = "The passkey's id"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = PasskeySpec, description = "The full writable shape; a `meta` member is ignored. A passkey is never created here: that takes the ceremony of a browser"),
    responses(
        (status = 200, description = "Renamed or unchanged (or a dry run)", body = PasskeyWritten,
            headers(("ETag" = String, description = "Strong entity tag after the write"))),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The account has no passkey with this id", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields: the name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_passkey(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, id, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn delete_inner(
    state: &AppState,
    id: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (_user, session) = browser_identity(&parts)?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let tokens = IssuedTokens::generate()?;
    let keep = Some((session.id, tokens.rotation()));
    let mut written = on_own(state, &parts, move |db, user, rp_id| {
        passkeys::remove(db, user, &id, &preconditions, keep, &ctx, rp_id)
    })
    .await?;
    if written.dry_run {
        return Ok(Json(written).into_response());
    }
    written.csrf_token = Some(tokens.csrf.to_hex());
    let mut response = Json(written).into_response();
    set_rotated_cookies(state, &mut response, &session, &tokens);
    Ok(response)
}

/// `DELETE /api/v1/account/passkeys/{id}`.
#[utoipa::path(
    delete,
    path = "/api/v1/account/passkeys/{id}",
    tag = "account",
    operation_id = "deletePasskey",
    params(
        ("id" = String, Path, description = "The passkey's id"),
        ("dry_run" = Option<bool>, Query, description = "Check and report, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Remove only if the current ETag matches"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Removed (or a dry run). Every other session of the account has ended, and this session got new tokens (both cookies are set, the new CSRF token is in the body). With the last second factor the recovery codes are gone too", body = PasskeyWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The account has no passkey with this id", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It is the only way left to log in (last-login-method), or the last factor that can pass a second step that stays on (last-second-factor)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_passkey(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    delete_inner(&state, id, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_output_of_the_answers_shows_no_secret() {
        let at = "2025-11-19T00:00:00Z";
        let site = crate::state::tests::state();
        let party = &site.passkeys().site().unwrap().party;
        let registration = PasskeyRegistrationOptions {
            ceremony: "5".repeat(64),
            expires_at: at.to_owned(),
            public_key: creation_options(party, "alice", &[7; USER_HANDLE_BYTES], &[8; 32], &[]),
        };
        assert_eq!(
            format!("{registration:?}"),
            format!("PasskeyRegistrationOptions {{ expires_at: {at:?}, .. }}")
        );
        let request = PasskeyRequestOptions {
            ceremony: "5".repeat(64),
            expires_at: at.to_owned(),
            public_key: request_options(party, &[8; 32], &[]),
        };
        assert_eq!(
            format!("{request:?}"),
            format!("PasskeyRequestOptions {{ expires_at: {at:?}, .. }}")
        );
        let added = PasskeyAdded {
            passkey: PasskeyDocument {
                body: PasskeySpec {
                    name: "Phone".to_owned(),
                },
                meta: passkeys::PasskeyMeta {
                    id: "0f".repeat(16),
                    etag: "\"tag\"".to_owned(),
                    created_at: at.to_owned(),
                    updated_at: at.to_owned(),
                    last_used_at: None,
                    synced: true,
                    rp_id: "app.example.com".to_owned(),
                    usable: true,
                },
            },
            csrf_token: "5".repeat(64),
            recovery_codes: Some(RecoveryCodes {
                codes: vec!["AAAA-BBBB-CCCC-DDDD".to_owned()],
                generated_at: at.to_owned(),
            }),
        };
        let shown = format!("{added:?}");
        assert!(shown.starts_with("PasskeyAdded { passkey: PasskeyDocument"));
        assert!(shown.ends_with(", .. }"), "{shown}");
        assert!(!shown.contains(&"5".repeat(64)) && !shown.contains("AAAA"));
    }

    #[test]
    fn a_stored_handle_of_another_length_is_an_error_not_a_new_one() {
        assert_ne!(handle_for(&[]).unwrap(), handle_for(&[]).unwrap());
        let mut passkey = Passkey {
            id: 1,
            user_id: 2,
            public_id: PasskeyId::from_bytes([1; 16]),
            credential_id: vec![1],
            public_key: vec![1],
            user_handle: vec![9; USER_HANDLE_BYTES],
            rp_id: "app.example.com".to_owned(),
            name: "Phone".to_owned(),
            sign_count: 0,
            backup_eligible: false,
            backed_up: false,
            transports: Vec::new(),
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
        };
        assert_eq!(
            handle_for(std::slice::from_ref(&passkey)).unwrap(),
            [9; USER_HANDLE_BYTES]
        );
        let _last = passkey.user_handle.pop();
        assert_eq!(
            handle_for(&[passkey]).unwrap_err().kind(),
            ProblemKind::Internal
        );
    }
}
