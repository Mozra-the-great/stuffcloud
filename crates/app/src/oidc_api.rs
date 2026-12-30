//! The routes of single sign-on (A-06, ADR 0043): the login through the provider, and what an account is
//! linked with.
//!
//! **The flow.** `.../options` gives the address of the provider; the browser goes there and comes back to
//! the page `/login/oidc`, which posts what it brought. Nothing changes on a `GET`. A login belongs to the
//! browser that began it by a cookie of its own, a link and a step-up to their session. Both of these ask for a
//! new login at the provider, whoever has a session there, and a link says once whose account it was (ADR 0054).
//!
//! **What a stranger learns.** Every login that fails is the same `401`: a wrong answer, a person without an
//! account here, a disabled account, a role that would go from the last usable admin. `503` says that the
//! provider does not work. Whoever is told that a login name is taken has logged in to the provider.
//!
//! **Throttles.** A refused answer counts for the client address like a wrong password. One that could not be
//! judged is nobody's guess: it has a count of its own (`crate::throttle::PROVIDER_RULE`), so a client secret
//! that was changed at the provider never holds back the login with a password (#448). For the account nothing
//! counts: a stranger cannot name one. A refused step-up or link counts for the sessions of the account
//! (ADR 0027).
//!
//! **Audit.** What a login does is in the audit log (`stuffcloud_db::Database::complete_provider_login`). A
//! refused one is only when it names an account: `login.failed` for a disabled one,
//! `login.refused_last_admin`; and `access.denied` for the refused step-up or link of a session, each at
//! most once a minute.

use std::fmt;

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::Login;
use stuffcloud_core::field::FieldErrorCode;
use stuffcloud_core::oidc::{Provisioning, login_name};
use stuffcloud_core::oidc_login::{FLOW_TTL_MS, ProviderAccountRequest, ProviderAnswer};
use stuffcloud_core::second_factor::step_up_expires_at;
use stuffcloud_core::token::Token;
use stuffcloud_db::{
    IdentityLink, IdentityStepUp, ProvidedAccount, ProviderLogin, ProviderPerson, SessionStart,
    WriteContext,
};
use utoipa::ToSchema;

use crate::access::{Attempt, SECOND_FACTOR_OVERDUE, audit_attempt, audit_refused_last_admin};
use crate::accounts::{
    Client, audit_failed_login, client_of, field, logged_in_response, or_refund, parse_body,
    throttled,
};
use crate::auth::{
    Authentication, IssuedTokens, clear_provider_cookie, new_session, new_token, note_rejection,
    provider_cookie, session_ended, set_provider_cookie, set_rotated_cookies,
};
use crate::ceremonies::Starter;
use crate::identities::{self, IdentityDocument, IdentityList, IdentityRemoved};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{rfc3339, write_query};
use crate::second_factor::{StepUpState, browser_identity, identity};
use crate::sessions::SessionState;
use crate::single_sign_on::{
    self, Failure, InSession, Person, Setup, not_configured, pending, required_setup, unavailable,
    without_login_time,
};
use crate::state::AppState;
use crate::throttle::{Reservation, account_key, id_key};

/// The end of a login below `/api/v1`.
pub const OIDC_LOGIN_PATH: &str = "/auth/oidc";
/// The start of a login below `/api/v1`.
pub const OIDC_LOGIN_OPTIONS_PATH: &str = "/auth/oidc/options";
/// The login name of a new account below `/api/v1`.
pub const OIDC_ACCOUNT_PATH: &str = "/auth/oidc/account";
/// The end of a step-up below `/api/v1`.
pub const OIDC_STEP_UP_PATH: &str = "/auth/step-up/oidc";
/// The start of a step-up below `/api/v1`.
pub const OIDC_STEP_UP_OPTIONS_PATH: &str = "/auth/step-up/oidc/options";
/// The linked accounts of the caller below `/api/v1`; a `POST` finishes a link.
pub const IDENTITIES_PATH: &str = "/account/identities";
/// The start of a link below `/api/v1`.
pub const IDENTITY_OPTIONS_PATH: &str = "/account/identities/options";
/// One of the linked accounts below `/api/v1`.
pub const IDENTITY_PATH: &str = "/account/identities/{id}";

/// The detail of every refused login through the provider, whatever the reason.
pub const INVALID_PROVIDER_LOGIN: &str =
    "the login through the provider was not accepted or has expired; try again";

/// Metric label of an answer that was refused (a login, a step-up or a link).
pub const REASON_PROVIDER_FAILED: &str = "provider_failed";
/// Metric label of a person who proved who they are and has no account here that may log in.
pub const REASON_PROVIDER_NO_ACCOUNT: &str = "provider_no_account";
/// Metric label of a login that would have taken the role of the last usable admin.
pub const REASON_PROVIDER_LAST_ADMIN: &str = "provider_last_admin";
/// Metric label of an answer that could not be judged.
pub const REASON_PROVIDER_UNAVAILABLE: &str = "provider_unavailable";

/// Where the browser goes.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProviderRedirect {
    /// The address at the provider. It works once and only for this browser.
    #[schema(
        example = "https://id.example.com/application/o/authorize/?response_type=code&client_id=stuffcloud"
    )]
    pub authorization_url: String,
    /// Until when the answer is taken (RFC 3339, UTC).
    pub expires_at: String,
}

/// Leaves the address out.
impl fmt::Debug for ProviderRedirect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRedirect")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// The answer to somebody whose account needs a login name.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct NameRequired {
    /// Send it with the name to `POST /api/v1/auth/oidc/account`.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub ticket: String,
    /// The name at the provider, which is taken here; absent when it cannot be a login name.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "alice")]
    pub taken: Option<String>,
    /// Until when the ticket works (RFC 3339, UTC).
    pub expires_at: String,
}

/// Leaves the ticket out.
impl fmt::Debug for NameRequired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NameRequired")
            .field("taken", &self.taken)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// `POST /api/v1/account/identities`: the link and the new CSRF token of the session.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IdentityLinked {
    /// The linked account.
    pub identity: IdentityDocument,
    /// What the provider calls the person whose account was linked, or their address there: show it, so that
    /// somebody else's is noticed. At most 65 characters, none of them invisible. It is only in this answer
    /// and is not stored. Absent when the provider says neither.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "alice")]
    pub account_name: Option<String>,
    /// Send this in the `X-CSRF-Token` header of every write from now on; the matching cookie
    /// is set by this answer. The CSRF token of the request no longer works.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub csrf_token: String,
}

/// Leaves the CSRF token and the person out.
impl fmt::Debug for IdentityLinked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdentityLinked")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

/// A token of a validated request.
fn token_of(text: &str) -> Result<Token, Problem> {
    Token::parse(text.as_bytes()).map_err(|error| Problem::internal(&error))
}

fn refused_login() -> Problem {
    Problem::with_detail(ProblemKind::InvalidCredentials, INVALID_PROVIDER_LOGIN)
}

/// The refusal of a step-up or a link: the browser has to start again.
fn refused_in_session() -> Problem {
    field("code", FieldErrorCode::InvalidValue, INVALID_PROVIDER_LOGIN)
}

/// Until when an answer or a name is waited for.
fn open_until(now: i64) -> Result<String, Problem> {
    rfc3339(now.saturating_add(FLOW_TTL_MS))
}

async fn login_options_inner(
    state: &AppState,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let setup = required_setup(state).await?;
    let expires_at = open_until(state.now_millis())?;
    let browser = new_token()?;
    let (authorization_url, begun) = single_sign_on::begin(state, &setup, false).await?;
    let flows = state.single_sign_on().flows();
    flows.open_login(begun, &browser, client_of(state, &parts).bucket);
    let mut response = Json(ProviderRedirect {
        authorization_url,
        expires_at,
    })
    .into_response();
    set_provider_cookie(response.headers_mut(), &browser);
    Ok(response)
}

/// `POST /api/v1/auth/oidc/options`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/oidc/options",
    tag = "auth",
    operation_id = "beginOidcLogin",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Where the browser goes to log in to the provider. It comes back to the page /login/oidc of the app address. Sets a cookie, so only this browser can finish the login, once, within ten minutes", body = ProviderRedirect),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance has no single sign-on (oidc-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The provider does not answer as it should (provider-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn begin_oidc_login(State(state): State<AppState>, request: Request<Body>) -> Response {
    login_options_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Logs a person in, and makes the account `create` when none is linked. `with_ticket`: whether that name was
/// chosen with a ticket, so what the provider said is not of this moment.
async fn log_in(
    state: &AppState,
    parts: &Parts,
    setup: &Setup,
    person: &Person,
    (create, with_ticket): (Option<Login>, bool),
    tokens: &IssuedTokens,
    now: i64,
) -> Result<ProviderLogin, Problem> {
    // The account is not known yet; the rest of a new session is.
    let session = new_session(state, parts, 0, tokens);
    let start = SessionStart {
        tokens: tokens.rotation(),
        replaces: session.replaces,
        max_per_user: session.max_per_user,
    };
    let timeouts = state.auth().timeouts;
    let issuer = setup.issuer.as_str().to_owned();
    let person = person.clone();
    state
        .db(move |db| {
            let account = create.as_ref().map(|login| ProvidedAccount {
                login,
                email: person.email.as_ref(),
                with_ticket,
            });
            let person = ProviderPerson {
                issuer: &issuer,
                subject: &person.subject,
                role: person.role,
                proven_at: person.proven_at,
            };
            db.complete_provider_login(&person, account.as_ref(), &start, &timeouts, now)
        })
        .await
}

/// The answer to a login that ended: with a session, or with the one refusal, booked for the client address
/// and for the account it names.
/// Says that a login took the role of an admin away and service accounts stay that may have to go too.
fn report_demotion(user_id: i64, service_accounts: &[String]) {
    if !service_accounts.is_empty() {
        tracing::warn!(
            target: "stuffcloud::security",
            user_id,
            service_accounts = service_accounts.len(),
            "a login through the provider took the role of an admin away: look at the service accounts and their tokens, which stay"
        );
    }
}

async fn answer_login(
    state: &AppState,
    mut reservation: Reservation<'_>,
    outcome: ProviderLogin,
    tokens: &IssuedTokens,
    method: &str,
    now: i64,
) -> Result<Response, Problem> {
    let reason = match outcome {
        ProviderLogin::LoggedIn {
            session,
            service_accounts_to_check,
        } => {
            let user_id = session.user.id;
            // As after any login. The session is written, so a failure of this read is no failure of it.
            reservation.remember(id_key(user_id));
            if let Ok(Some(profile)) = state.db(move |db| db.profile(user_id)).await {
                for typed in std::iter::once(&profile.user.login).chain(profile.email.as_ref()) {
                    reservation.remember(account_key(typed));
                }
            }
            reservation.succeeded(now);
            report_demotion(user_id, &service_accounts_to_check);
            let mut response = logged_in_response(state, StatusCode::OK, &session, tokens, None)?;
            clear_provider_cookie(response.headers_mut());
            return Ok(response);
        }
        ProviderLogin::Disabled(user_id) => {
            audit_failed_login(state, user_id);
            REASON_PROVIDER_NO_ACCOUNT
        }
        // The provider knows who it is, so nothing counts against anybody, and the person may read why.
        ProviderLogin::FactorOverdue {
            user_id,
            service_accounts_to_check,
        } => {
            report_demotion(user_id, &service_accounts_to_check);
            reservation.refund();
            note_rejection(state, SECOND_FACTOR_OVERDUE, method);
            return Err(Problem::factor_overdue());
        }
        ProviderLogin::LastAdmin(user_id) => {
            audit_refused_last_admin(state, user_id).await;
            REASON_PROVIDER_LAST_ADMIN
        }
        ProviderLogin::AlreadyLinked => REASON_PROVIDER_FAILED,
        ProviderLogin::Unknown | ProviderLogin::LoginTaken => REASON_PROVIDER_NO_ACCOUNT,
    };
    reservation.failed(now);
    note_rejection(state, reason, method);
    Err(refused_login())
}

/// The answer that asks for a login name. The cookie of the login stays: it belongs to the ticket too.
fn ask_for_name(
    state: &AppState,
    client: Client,
    setup: &Setup,
    person: Person,
    browser: &Token,
    now: i64,
) -> Result<Response, Problem> {
    let ticket = new_token()?;
    let answer = NameRequired {
        ticket: ticket.to_hex(),
        taken: person
            .username
            .as_deref()
            .and_then(login_name)
            .map(|login| login.as_str().to_owned()),
        expires_at: open_until(now)?,
    };
    let pending = pending(person, browser, setup.etag.clone());
    state
        .single_sign_on()
        .flows()
        .open_name(&ticket, pending, client.bucket, now);
    let mut response = (StatusCode::ACCEPTED, Json(answer)).into_response();
    set_provider_cookie(response.headers_mut(), browser);
    Ok(response)
}

async fn login_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let answer: ProviderAnswer = parse_body(&parts, body).await?;
    let setup = required_setup(state).await?;
    let method = parts.method.as_str();
    let client = client_of(state, &parts);
    let given = token_of(&answer.state)?;
    let browser = provider_cookie(&parts.headers);
    let reservation = state
        .accounts()
        .throttles()
        .reserve_client(client.bucket, state.now_millis())
        .map_err(|wait| throttled(state, wait, method))?
        .with_exemptions(client.exemptions);
    let call = state
        .accounts()
        .throttles()
        .reserve_provider(client.bucket, state.now_millis());
    let call = match call {
        Ok(call) => call,
        Err(wait) => {
            reservation.refund();
            return Err(throttled(state, wait, method));
        }
    };
    let flows = state.single_sign_on().flows();
    let flow = flows.take_login(&given, browser.as_ref(), state.now_millis());
    let (Some(flow), Some(browser)) = (flow, browser) else {
        call.refund();
        reservation.failed(state.now_millis());
        note_rejection(state, REASON_PROVIDER_FAILED, method);
        return Err(refused_login());
    };
    // While the provider is asked nothing is a guess: a hang-up counts as a call without a verdict.
    let place = reservation.unchecked();
    let person = single_sign_on::person(state, &setup, &flow, &answer, false).await;
    let now = state.now_millis();
    let person = match person {
        Ok(person) => person,
        // The second one is no answer to a login, which asks for no new one.
        Err(Failure::Refused | Failure::NoLoginTime) => {
            call.judged();
            place.checking().failed(now);
            note_rejection(state, REASON_PROVIDER_FAILED, method);
            return Err(refused_login());
        }
        Err(Failure::Unavailable) => {
            call.failed(now);
            note_rejection(state, REASON_PROVIDER_UNAVAILABLE, method);
            return Err(unavailable());
        }
    };
    call.judged();
    let reservation = place.checking();
    let creates = setup.oidc.provisioning == Provisioning::Create;
    let name = person
        .username
        .as_deref()
        .and_then(login_name)
        .filter(|_name| creates);
    let has_name = name.is_some();
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let outcome = log_in(state, &parts, &setup, &person, (name, false), &tokens, now).await;
    let (reservation, outcome) = or_refund(reservation, outcome)?;
    let needs_name = outcome == ProviderLogin::LoginTaken
        || (outcome == ProviderLogin::Unknown && creates && !has_name);
    if needs_name {
        reservation.refund();
        return ask_for_name(state, client, &setup, person, &browser, now);
    }
    answer_login(state, reservation, outcome, &tokens, method, now).await
}

/// `POST /api/v1/auth/oidc`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/oidc",
    tag = "auth",
    operation_id = "loginOidc",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = ProviderAnswer, description = "The parameters state, code and iss the provider sent the browser back with"),
    responses(
        (status = 200, description = "Logged in, no further step: the new session and its CSRF token (sets both cookies; the previous session of the browser has ended). The role is the one the groups give, if groups are mapped", body = SessionState),
        (status = 202, description = "The person is new here and has to choose a login name, because the one at the provider is taken or cannot be one. If the account with that name is theirs, they log in to it and link it instead", body = NameRequired),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The answer was refused, the login is unknown, used, expired or of another browser, or the person has no account here that may log in: the same answer for all of them", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance has no single sign-on (oidc-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
        (status = 503, description = "The provider does not answer as it should (provider-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn login_oidc(State(state): State<AppState>, request: Request<Body>) -> Response {
    login_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn account_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let form: ProviderAccountRequest = parse_body(&parts, body).await?;
    // The document was validated when it was read; this cannot fail for one that was.
    let login = Login::parse(&form.login).map_err(|error| Problem::internal(&error))?;
    let setup = required_setup(state).await?;
    let method = parts.method.as_str();
    let client = client_of(state, &parts);
    let ticket = token_of(&form.ticket)?;
    let browser = provider_cookie(&parts.headers);
    let now = state.now_millis();
    let reservation = state
        .accounts()
        .throttles()
        .reserve_client(client.bucket, now)
        .map_err(|wait| throttled(state, wait, method))?
        .with_exemptions(client.exemptions);
    let flows = state.single_sign_on().flows();
    let tried = flows
        .take_name(&ticket, browser.as_ref(), now)
        .filter(|tried| {
            tried.pending().etag == setup.etag && setup.oidc.provisioning == Provisioning::Create
        });
    let Some(tried) = tried else {
        reservation.failed(now);
        note_rejection(state, REASON_PROVIDER_FAILED, method);
        return Err(refused_login());
    };
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let person = &tried.pending().person;
    let outcome = log_in(
        state,
        &parts,
        &setup,
        person,
        (Some(login), true),
        &tokens,
        now,
    )
    .await;
    let (reservation, outcome) = or_refund(reservation, outcome)?;
    if outcome == ProviderLogin::LoginTaken {
        reservation.refund();
        flows.put_name_back(tried);
        return Err(field(
            "login",
            FieldErrorCode::Taken,
            "this login name is taken",
        ));
    }
    answer_login(state, reservation, outcome, &tokens, method, now).await
}

/// `POST /api/v1/auth/oidc/account`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/oidc/account",
    tag = "auth",
    operation_id = "createOidcAccount",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = ProviderAccountRequest, description = "The ticket of the 202 answer and a login name"),
    responses(
        (status = 200, description = "The account is made and logged in: the new session and its CSRF token (sets both cookies)", body = SessionState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "The ticket is unknown, used, expired or of another browser, the settings have changed, or the person has an account by now. Log in to the provider again", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance has no single sign-on (oidc-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or the login name is taken (code taken): the ticket works for four more names", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
    ),
)]
pub async fn create_oidc_account(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    account_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Begins a link or a step-up for the session of a request.
async fn begin_in_session(
    state: &AppState,
    parts: &Parts,
    kind: InSession,
) -> Result<Response, Problem> {
    let (user, session) = browser_identity(parts)?;
    state.still_admits(&Authentication::of(parts)).await?;
    let setup = required_setup(state).await?;
    let user_id = user.id;
    let (linked, live) = state
        .db(move |db| Ok((db.identities(user_id)?, db.session_ids(user_id)?)))
        .await?;
    match (kind, linked.iter().any(|identity| identity.usable)) {
        (InSession::Link, true) => return Err(already_linked()),
        (InSession::StepUp, false) => {
            return Err(Problem::with_detail(
                ProblemKind::Conflict,
                "the account is not linked with an account of the provider; confirm the password or a passkey",
            ));
        }
        _ => {}
    }
    let expires_at = open_until(state.now_millis())?;
    let (authorization_url, begun) = single_sign_on::begin(state, &setup, true).await?;
    let starter = Starter {
        user_id,
        session_id: session.id,
    };
    let flows = state.single_sign_on().flows();
    flows.open_in_session(begun, kind, starter, &live);
    Ok(Json(ProviderRedirect {
        authorization_url,
        expires_at,
    })
    .into_response())
}

fn already_linked() -> Problem {
    Problem::with_detail(
        ProblemKind::Conflict,
        "the account is linked with an account of the provider already; unlink it first",
    )
}

/// `POST /api/v1/auth/step-up/oidc/options`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/step-up/oidc/options",
    tag = "auth",
    operation_id = "beginOidcStepUp",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Where the browser goes: the provider is asked for a new login, whatever session the person has there. Only this session can finish it, once, within ten minutes", body = ProviderRedirect),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account is not linked, or this instance has no single sign-on (oidc-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The provider does not answer as it should (provider-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn begin_oidc_step_up(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    begin_in_session(&state, &parts, InSession::StepUp)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/account/identities/options`.
#[utoipa::path(
    post,
    path = "/api/v1/account/identities/options",
    tag = "account",
    operation_id = "beginIdentityLink",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Where the browser goes to log in to the account of the provider that is to be linked: the provider is asked for a new login, whatever session somebody has there. Only this session can finish it, once, within ten minutes", body = ProviderRedirect),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account is linked already, or this instance has no single sign-on (oidc-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The provider does not answer as it should (provider-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn begin_identity_link(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    begin_in_session(&state, &parts, InSession::Link)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// A checked answer that a session brought back.
struct Confirmed<'a> {
    reservation: Reservation<'a>,
    setup: Setup,
    person: Person,
    now: i64,
}

/// Checks what a session brought back from the provider for a link or a step-up.
async fn confirm<'a>(
    state: &'a AppState,
    parts: &Parts,
    body: Body,
    (kind, attempt): (InSession, Attempt),
) -> Result<Confirmed<'a>, Problem> {
    let (user, session) = browser_identity(parts)?;
    let answer: ProviderAnswer = parse_body(parts, body).await?;
    let setup = required_setup(state).await?;
    let method = parts.method.as_str();
    let given = token_of(&answer.state)?;
    let client = client_of(state, parts).bucket;
    let throttles = state.accounts().throttles();
    // Until the provider has judged the answer it is no guess, so a drop gives the place back.
    let place = throttles
        .reserve_in_session(client, user.id, state.now_millis())
        .map_err(|wait| throttled(state, wait, method))?
        .unchecked();
    // As with a passkey: a request held open across "log out everywhere" is no attempt (#342).
    state.still_admits(&Authentication::of(parts)).await?;
    let call = throttles
        .reserve_provider(client, state.now_millis())
        .map_err(|wait| throttled(state, wait, method))?;
    let starter = Starter {
        user_id: user.id,
        session_id: session.id,
    };
    let flows = state.single_sign_on().flows();
    let checked = match flows.take_in_session(&given, kind, starter, state.now_millis()) {
        None => {
            call.refund();
            Err(Failure::Refused)
        }
        Some(flow) => {
            let checked = single_sign_on::person(state, &setup, &flow, &answer, true).await;
            if checked == Err(Failure::Unavailable) {
                call.failed(state.now_millis());
            } else {
                call.judged();
            }
            checked
        }
    };
    let now = state.now_millis();
    match checked {
        Ok(person) => Ok(Confirmed {
            reservation: place.checking(),
            setup,
            person,
            now,
        }),
        Err(Failure::Refused) => {
            place.checking().failed(now);
            note_rejection(state, REASON_PROVIDER_FAILED, method);
            audit_attempt(state, user.id, attempt).await;
            Err(refused_in_session())
        }
        Err(Failure::Unavailable) => {
            note_rejection(state, REASON_PROVIDER_UNAVAILABLE, method);
            Err(unavailable())
        }
        Err(Failure::NoLoginTime) => {
            note_rejection(state, REASON_PROVIDER_UNAVAILABLE, method);
            Err(without_login_time())
        }
    }
}

async fn step_up_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let kind = (InSession::StepUp, Attempt::StepUpProvider);
    let Confirmed {
        reservation,
        setup,
        person,
        now,
    } = confirm(state, &parts, body, kind).await?;
    // The check asked for the time of the new login, so it is there.
    let proven_at = person.proven_at.unwrap_or_default();
    let (reservation, expires_at) = or_refund(reservation, rfc3339(step_up_expires_at(proven_at)))?;
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let rotation = tokens.rotation();
    let (user_id, session_id) = (user.id, session.id);
    let issuer = setup.issuer.as_str().to_owned();
    let outcome = state
        .db_as(&Authentication::of(&parts), move |db| {
            let who = (issuer.as_str(), person.subject.as_str());
            db.step_up_with_identity(user_id, session_id, who, proven_at, &rotation, now)
        })
        .await;
    let (reservation, outcome) = or_refund(reservation, outcome)?;
    match outcome {
        IdentityStepUp::Accepted => {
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
        IdentityStepUp::NoSession => {
            reservation.refund();
            Err(session_ended())
        }
        IdentityStepUp::NotLinked => {
            reservation.failed(now);
            note_rejection(state, REASON_PROVIDER_FAILED, parts.method.as_str());
            audit_attempt(state, user.id, Attempt::StepUpProvider).await;
            Err(refused_in_session())
        }
    }
}

/// `POST /api/v1/auth/step-up/oidc`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/step-up/oidc",
    tag = "auth",
    operation_id = "stepUpOidc",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = ProviderAnswer, description = "The parameters state, code and iss the provider sent the browser back with"),
    responses(
        (status = 200, description = "The session counts as freshly authenticated until `expires_at`, counted from the login at the provider, and it got new tokens (both cookies are set, the new CSRF token is in the body; the old session token and CSRF token are dead)", body = StepUpState),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "This instance has no single sign-on (oidc-not-configured), or the provider does not say when the person logged in there (provider-without-login-time)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or an answer that was refused, shows no new login, is of another person, or belongs to a login that is unknown, used or expired (field `code`)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
        (status = 503, description = "The provider does not answer as it should (provider-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn step_up_oidc(State(state): State<AppState>, request: Request<Body>) -> Response {
    step_up_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn link_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let kind = (InSession::Link, Attempt::LinkProvider);
    let Confirmed {
        reservation,
        setup,
        person,
        now,
    } = confirm(state, &parts, body, kind).await?;
    let (reservation, tokens) = or_refund(reservation, IssuedTokens::generate())?;
    let rotation = tokens.rotation();
    let (user_id, session_id) = (user.id, session.id);
    let issuer = setup.issuer.as_str().to_owned();
    let account_name = person.shown();
    let outcome = state
        .db_as(&Authentication::of(&parts), move |db| {
            let person = ProviderPerson {
                issuer: &issuer,
                subject: &person.subject,
                role: person.role,
                proven_at: person.proven_at,
            };
            db.link_identity(user_id, &person, session_id, &rotation, now)
        })
        .await;
    let (reservation, outcome) = or_refund(reservation, outcome)?;
    // The answer was right, whatever comes of it: no guess was made.
    reservation.refund();
    match outcome {
        IdentityLink::Linked(identity) => {
            let mut response = (
                StatusCode::CREATED,
                Json(IdentityLinked {
                    identity: identities::document(identity)?,
                    account_name,
                    csrf_token: tokens.csrf.to_hex(),
                }),
            )
                .into_response();
            set_rotated_cookies(state, &mut response, &session, &tokens);
            Ok(response)
        }
        IdentityLink::Taken => {
            note_rejection(state, REASON_PROVIDER_FAILED, parts.method.as_str());
            audit_attempt(state, user.id, Attempt::LinkedProvider).await;
            Err(Problem::with_detail(
                ProblemKind::Conflict,
                "this account of the provider belongs to another account here",
            ))
        }
        IdentityLink::AlreadyLinked => Err(already_linked()),
        IdentityLink::NotConfigured => Err(not_configured()),
        IdentityLink::NoSession => Err(session_ended()),
    }
}

/// `POST /api/v1/account/identities`.
#[utoipa::path(
    post,
    path = "/api/v1/account/identities",
    tag = "account",
    operation_id = "linkIdentity",
    params(
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    request_body(content = ProviderAnswer, description = "The parameters state, code and iss the provider sent the browser back with"),
    responses(
        (status = 201, description = "Linked: that account of the provider logs in to this account from now on; `account_name` says whose it is there. Every other session of the account has ended, and this session got new tokens (both cookies are set, the new CSRF token is in the body)", body = IdentityLinked),
        (status = 400, description = "Malformed body", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account of the provider belongs to another account here, this account is linked already, the provider does not say when the person logged in there (provider-without-login-time), or this instance has no single sign-on (oidc-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, or an answer that was refused, shows no new login, or belongs to a login that is unknown, used, expired or of another session (field `code`)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many failed attempts; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next attempt is checked"))),
        (status = 503, description = "The provider does not answer as it should (provider-unavailable)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn link_identity(State(state): State<AppState>, request: Request<Body>) -> Response {
    link_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/account/identities`.
#[utoipa::path(
    get,
    path = "/api/v1/account/identities",
    tag = "account",
    operation_id = "listIdentities",
    responses(
        (status = 200, description = "The accounts of the provider the caller's account is linked with, oldest first", body = IdentityList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_identities(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    list_inner(&state, &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn list_inner(state: &AppState, parts: &Parts) -> Result<Response, Problem> {
    let (user, _session) = identity(parts)?;
    let list = state
        .db_as(&Authentication::of(parts), move |db| {
            Ok(identities::list(db, &user))
        })
        .await??;
    Ok(Json(list).into_response())
}

async fn unlink_inner(state: &AppState, id: String, parts: &Parts) -> Result<Response, Problem> {
    let (user, session) = browser_identity(parts)?;
    let caller = Authentication::of(parts);
    let ctx = WriteContext {
        now: state.now_millis(),
        actor: caller.actor(),
        dry_run: write_query(parts)?.dry_run,
    };
    let tokens = IssuedTokens::generate()?;
    let keep = Some((session.id, tokens.rotation()));
    let rp_id = state.passkeys().rp_id().map(str::to_owned);
    let mut removed = state
        .db_as(&caller, move |db| {
            Ok(identities::unlink(
                db,
                &user,
                &id,
                keep,
                &ctx,
                rp_id.as_deref(),
            ))
        })
        .await??;
    if removed.dry_run {
        return Ok(Json(removed).into_response());
    }
    removed.csrf_token = Some(tokens.csrf.to_hex());
    let mut response = Json(removed).into_response();
    set_rotated_cookies(state, &mut response, &session, &tokens);
    Ok(response)
}

/// `DELETE /api/v1/account/identities/{id}`.
#[utoipa::path(
    delete,
    path = "/api/v1/account/identities/{id}",
    tag = "account",
    operation_id = "unlinkIdentity",
    params(
        ("id" = String, Path, description = "The id of the link"),
        ("dry_run" = Option<bool>, Query, description = "Check and report, change nothing"),
        ("X-CSRF-Token" = String, Header, description = "The CSRF token from GET /api/v1/auth/session"),
    ),
    responses(
        (status = 200, description = "Unlinked (or a dry run). Every other session of the account has ended, and this session got new tokens (both cookies are set, the new CSRF token is in the body)", body = IdentityRemoved),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated, or the session ended while the request was handled (nothing was changed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token), and it must have confirmed its password or a passkey recently (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The account has no link with this id", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It is the only way left to log in (last-login-method)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn unlink_identity(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    unlink_inner(&state, id, &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_output_of_the_answers_shows_no_secret() {
        let secret = "5".repeat(64);
        let at = "2025-11-19T00:00:00Z".to_owned();
        let redirect = ProviderRedirect {
            authorization_url: secret.clone(),
            expires_at: at.clone(),
        };
        let name = NameRequired {
            ticket: secret.clone(),
            taken: Some("alice".to_owned()),
            expires_at: at.clone(),
        };
        let linked = IdentityLinked {
            identity: IdentityDocument {
                id: "7".to_owned(),
                issuer: "https://id.example.com".to_owned(),
                usable: true,
                created_at: at.clone(),
                last_login_at: None,
            },
            account_name: Some("person-there".to_owned()),
            csrf_token: secret.clone(),
        };
        let removed = IdentityRemoved {
            result: crate::resource::WriteChange::Deleted,
            dry_run: false,
            csrf_token: Some(secret.clone()),
        };
        for (shown, part) in [
            (format!("{redirect:?}"), at.as_str()),
            (format!("{name:?}"), "alice"),
            (format!("{linked:?}"), "id: \"7\""),
            (format!("{removed:?}"), "dry_run: false"),
        ] {
            assert!(shown.contains(part) && shown.ends_with(".. }"), "{shown}");
            assert!(!shown.contains(&secret), "a secret is shown");
            assert!(!shown.contains("person-there"), "a person is shown");
        }
    }
}
