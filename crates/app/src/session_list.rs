//! The sessions of an account, to look at and to end (#512, ADR 0075). The routes and `stuffcloud-app session` share the functions here.
//!
//! - `GET /api/v1/account/sessions` lists the own ones, for a browser session only.
//! - `DELETE /api/v1/account/sessions/{id}` ends one of them. It needs a session that was confirmed a moment ago: otherwise somebody with a
//!   stolen one could end every new session of the owner and keep their own. The logout and "sign out everywhere"
//!   ([`crate::sessions`]) need no confirmation, so the owner always has a way to throw everybody out at once.
//! - `DELETE /api/v1/admin/users/{login}/sessions` ends all of a person without disabling the account.
//!
//! Both `DELETE`s have one of the places that are kept for ending access (ADR 0070).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account::Login;
use stuffcloud_core::query::SessionsQuery;
use stuffcloud_core::session::{SignedInWith, Timeouts};
use stuffcloud_db::{Along, Database, ListedSession, PersonSignOut, SignedOut, WriteContext};
use utoipa::ToSchema;

use crate::access::OWN_ACCOUNT;
use crate::auth::Authentication;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::rfc3339;
use crate::second_factor::browser_identity;
use crate::sessions::{EndedSessions, clear_cookies, no_session};
use crate::state::AppState;
use crate::token_api::{caller, write, write_context_with};

/// The own sessions below `/api/v1`.
pub const OWN_SESSIONS_PATH: &str = "/account/sessions";
/// One of the own sessions below `/api/v1`.
pub const OWN_SESSION_PATH: &str = "/account/sessions/{id}";
/// The sessions of a person below `/api/v1`.
pub const USER_SESSIONS_PATH: &str = "/admin/users/{login}/sessions";

/// A session of the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionEntry {
    /// The id that ends it: random, and it stays the same as long as the session lives. It gives no access.
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub id: String,
    /// When it began: the login (RFC 3339, UTC).
    pub created_at: String,
    /// When it was last used (RFC 3339, UTC). It is written down at most once a minute.
    pub last_used_at: String,
    /// How its owner logged in. Absent for a session that began before this was stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_in_with: Option<SignedInWith>,
    /// Whether it is the session that asks.
    pub current: bool,
}

/// `GET /api/v1/account/sessions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionList {
    /// Every valid session of the account, the newest login first.
    pub sessions: Vec<SessionEntry>,
}

/// The document of `sessions`; `current` is the number of the session that asks.
fn document(sessions: Vec<ListedSession>, current: Option<i64>) -> Result<SessionList, Problem> {
    let sessions = sessions
        .into_iter()
        .map(|session| {
            Ok(SessionEntry {
                created_at: rfc3339(session.created_at)?,
                last_used_at: rfc3339(session.last_seen_at)?,
                signed_in_with: session.signed_in_with,
                current: current == Some(session.id),
                id: session.public_id,
            })
        })
        .collect::<Result<_, Problem>>()?;
    Ok(SessionList { sessions })
}

/// The valid sessions of the account `user_id`; `current` is the number of the session that asks.
///
/// # Errors
///
/// 500 when the database fails.
pub(crate) fn list(
    db: &Database,
    user_id: i64,
    current: Option<i64>,
    timeouts: &Timeouts,
    now: i64,
) -> Result<SessionList, Problem> {
    let sessions = db
        .sessions_of(user_id, timeouts, now)
        .map_err(|error| Problem::database(&error))?;
    document(sessions, current)
}

/// Ends the session `id` of the account `user_id` and says whether it was `current`, the number of the session that asks.
///
/// # Errors
///
/// 404 when the account has no such session: the same for an id of somebody else, an unknown one and a text that is no id. 500.
pub(crate) fn end(
    db: &Database,
    user_id: i64,
    id: &str,
    current: Option<i64>,
    actor: Option<&str>,
    now: i64,
) -> Result<bool, Problem> {
    let ended = db
        .end_session_of(user_id, id, current, actor, now)
        .map_err(|error| Problem::database(&error))?;
    match ended {
        Some(number) => Ok(current == Some(number)),
        None => Err(Problem::with_detail(
            ProblemKind::NotFound,
            "this account has no session with this id; it may have ended already",
        )),
    }
}

/// The document of what ended.
pub(crate) fn ended_document(ended: &SignedOut) -> EndedSessions {
    let count = |number: usize| u64::try_from(number).unwrap_or(u64::MAX);
    EndedSessions {
        ended: count(ended.sessions),
        revoked_tokens: count(ended.tokens.len()),
        ended_edit_links: count(ended.edit_links),
    }
}

/// What goes along with the sessions.
pub(crate) const fn along(query: SessionsQuery) -> Along {
    Along {
        tokens: query.revoke_tokens,
        edit_links: query.end_edit_links,
    }
}

/// Ends every session of the person `login`, whose account stays as it is. `own_id` is the account that asks (`None` for the operator's
/// command line); `done` gets the id of the account in the same job.
///
/// # Errors
///
/// 404 (also for a service account), 409 for the own account, 500.
pub(crate) fn end_all(
    db: &Database,
    login: &str,
    own_id: Option<i64>,
    query: SessionsQuery,
    ctx: &WriteContext,
    done: impl FnOnce(i64),
) -> Result<EndedSessions, Problem> {
    let not_found = || {
        Problem::with_detail(
            ProblemKind::NotFound,
            format!("no person has the login name {login:?}"),
        )
    };
    let parsed = Login::parse(login).map_err(|_not_a_login| not_found())?;
    match db
        .sign_out_person(&parsed, own_id, along(query), ctx)
        .map_err(|error| Problem::database(&error))?
    {
        PersonSignOut::Done { user_id, ended } => {
            done(user_id);
            Ok(ended_document(&ended))
        }
        PersonSignOut::NotFound => Err(not_found()),
        PersonSignOut::ServiceAccount => Err(Problem::with_detail(
            ProblemKind::NotFound,
            format!("{login:?} is a service account: it has API tokens and never a session"),
        )),
        PersonSignOut::OwnAccount => Err(Problem::with_detail(
            ProblemKind::OwnAccount,
            "this is your own account; sign out everywhere with DELETE /api/v1/auth/sessions, which needs no confirmation",
        )
        .refused_by(OWN_ACCOUNT)),
    }
}

async fn list_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, session) = browser_identity(&parts)?;
    let timeouts = state.auth().timeouts;
    let now = state.now_millis();
    let sessions = state
        .db(move |db| Ok(list(db, user.id, Some(session.id), &timeouts, now)))
        .await??;
    Ok(Json(sessions).into_response())
}

/// `GET /api/v1/account/sessions`.
#[utoipa::path(
    get,
    path = "/api/v1/account/sessions",
    tag = "account",
    operation_id = "listSessions",
    responses(
        (status = 200, description = "The valid sessions of the account, the newest login first: when each began, when it was last used, how its owner logged in and whether it is this one. The server stores neither the browser nor the address", body = SessionList),
        (status = 401, description = "There is no session", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "A browser session is needed (not an API token)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_sessions(State(state): State<AppState>, request: Request<Body>) -> Response {
    list_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn end_inner(
    state: &AppState,
    id: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let caller = Authentication::of(&parts);
    let session = caller.session().ok_or_else(no_session)?;
    let (user_id, number) = (session.user.id, session.id);
    let actor = caller.actor();
    let now = state.now_millis();
    let was_current = write(state, &parts, move |db| {
        end(db, user_id, &id, Some(number), actor.as_deref(), now)
    })
    .await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    if was_current {
        clear_cookies(&mut response);
    }
    Ok(response)
}

/// `DELETE /api/v1/account/sessions/{id}`.
#[utoipa::path(
    delete,
    path = "/api/v1/account/sessions/{id}",
    tag = "account",
    operation_id = "endSession",
    params(
        ("id" = String, Path, description = "The id of the session from GET /api/v1/account/sessions"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions; the generated client adds it when given `csrfToken`)"),
    ),
    responses(
        (status = 204, description = "The session has ended: its next request, and every write it has not finished, gets a 401. When it was the one that asks, both cookies are deleted"),
        (status = 401, description = "There is no session", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The session needs a step-up (step-up-required; DELETE /api/v1/auth/session and DELETE /api/v1/auth/sessions need none), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The account has no session with this id: it has ended, belongs to somebody else or never was", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn end_one_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    end_inner(&state, id, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn end_user_inner(
    state: &AppState,
    login: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let own_id = caller(&parts)?.id;
    let query = SessionsQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    let ctx = write_context_with(state, &parts, false)?;
    let counts = state.clone();
    let ended = write(state, &parts, move |db| {
        end_all(db, &login, Some(own_id), query, &ctx, |user_id| {
            // As when the person does it: what a thief tried in a session must not hold the next one back (#331).
            counts.accounts().throttles().forget_sessions(user_id);
        })
    })
    .await?;
    Ok(Json(ended).into_response())
}

/// `DELETE /api/v1/admin/users/{login}/sessions`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/users/{login}/sessions",
    tag = "admin",
    operation_id = "endUserSessions",
    params(
        ("login" = String, Path, description = "The person's login name"),
        ("revoke_tokens" = Option<bool>, Query, description = "`true`: also revoke every API token of the account and what they made (default: the tokens stay)"),
        ("end_edit_links" = Option<bool>, Query, description = "`true`: also end every edit link of the texts of the account (default: the links stay)"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Every session of the person has ended, with what was asked for along with them; none is fine. The account stays as it is, and the person can log in again", body = EndedSessions),
        (status = 400, description = "Malformed or unknown query parameter", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account lacks the permission admin:users:write, the session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No person has this login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It is the caller's own account (own-account): DELETE /api/v1/auth/sessions signs that out everywhere", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn end_user_sessions(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    end_user_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
