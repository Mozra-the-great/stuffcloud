//! The session endpoints (A-02): `/api/v1/auth/session` and `/api/v1/auth/sessions`.
//!
//! - `GET /auth/session` tells the client who it is and hands out the CSRF token every write
//!   needs (it also sets the `__Host-stuffcloud-csrf` cookie when the browser has no valid
//!   one). Anonymous clients get a token too, so the login form is protected. It only reads
//!   the session: a new token for a session is stored only when the request may bind one
//!   ([`crate::auth::may_bind_csrf`]: same-origin, from the user, or without `Sec-Fetch-Site`).
//! - `DELETE /auth/session` ends the current session (logout).
//! - `DELETE /auth/sessions` ends every session of the account (logout everywhere) and forgets the
//!   failed step-ups they made ([`crate::throttle::Throttles::forget_sessions`], #331);
//!   `?revoke_tokens=true` also revokes every API token of the account and what they made
//!   (ADR 0023 addendum, #299). Tokens are kept by default: they are the account's automation, and
//!   ending the sessions does not say they leaked. `?end_edit_links=true` ends the edit links of the
//!   texts of the account (ADR 0069 addendum), which stay by default too.
//!
//! The list of the sessions and the end of a single one are in [`crate::session_list`].
//!
//! Logging in is not here: it is part of the login flows (`crate::accounts` for passwords,
//! A-04 to A-06 for the others), which start the session through [`crate::auth::start_session`]
//! (a password login: `Database::complete_password_login`, its second step:
//! `Database::complete_second_step`) and answer with [`describe`].

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::policy::Hold;
use stuffcloud_core::query::SessionsQuery;
use stuffcloud_core::second_factor::fresh_until;
use stuffcloud_core::session::{Role, Timeouts, UserKind};
use stuffcloud_core::token::Token;
use stuffcloud_db::auth::{actor, session_actor};
use stuffcloud_db::{Session, token_hash};
use utoipa::ToSchema;

use crate::auth::{
    Authentication, CSRF_COOKIE, SESSION_COOKIE, append_cookie, bound_to, csrf_cookie,
    may_bind_csrf, new_token,
};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::rfc3339;
use crate::session_list::{along, ended_document};
use crate::state::AppState;

/// Route of the current session below `/api/v1`.
pub const SESSION_PATH: &str = "/auth/session";

/// Route of all sessions of the account below `/api/v1`.
pub const SESSIONS_PATH: &str = "/auth/sessions";

/// The account of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionUser {
    /// Login name.
    pub login: String,
    /// Role.
    pub role: Role,
    /// Account kind (always `person` for a browser session).
    pub kind: UserKind,
}

/// The lifetime of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionTimes {
    /// Login time (RFC 3339, UTC).
    pub created_at: String,
    /// The session ends at this time if it is not used before (RFC 3339, UTC).
    pub idle_expires_at: String,
    /// The session ends at this time at the latest (RFC 3339, UTC).
    pub absolute_expires_at: String,
    /// Until when the session counts as freshly authenticated (RFC 3339, UTC): operations that
    /// need a step-up (`step-up-required`) work until then. Absent once it has passed; send
    /// `POST /api/v1/auth/step-up` to start it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_up_expires_at: Option<String>,
}

/// `GET /api/v1/auth/session`.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SessionState {
    /// Whether the request carried a valid session.
    pub authenticated: bool,
    /// Send this in the `X-CSRF-Token` header of every write (the browser keeps the matching
    /// cookie).
    #[schema(example = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0")]
    pub csrf_token: String,
    /// The account (only with a session).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<SessionUser>,
    /// The lifetime (only with a session).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionTimes>,
    /// How many recovery codes are left; only in the answer to a login that a recovery code completed (`GET /api/v1/account/second-factor` always says it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_codes_remaining: Option<u64>,
    /// Whether the account needs a second factor and has none (settings group `second-factor`, ADR 0077): until it has
    /// set one up, almost every route answers 403 `second-factor-setup-required`.
    /// Always sent; optional in the schema because it came later (a client reads a missing one as `false`).
    #[schema(required = false)]
    pub second_factor_setup_required: bool,
    /// Whether the time for that is over: the account is locked until an admin releases it, and only logging out works
    /// (403 `second-factor-overdue`, ADR 0080). No login starts such a session; one that was there before can get into this state.
    /// Always sent; optional in the schema because it came later (a client reads a missing one as `false`).
    #[schema(required = false)]
    pub second_factor_overdue: bool,
}

/// Leaves the CSRF token out.
impl std::fmt::Debug for SessionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionState")
            .field("authenticated", &self.authenticated)
            .field("user", &self.user)
            .field("session", &self.session)
            .field("recovery_codes_remaining", &self.recovery_codes_remaining)
            .field(
                "second_factor_setup_required",
                &self.second_factor_setup_required,
            )
            .field("second_factor_overdue", &self.second_factor_overdue)
            .finish_non_exhaustive()
    }
}

/// `DELETE /api/v1/auth/sessions` and `DELETE /api/v1/admin/users/{login}/sessions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct EndedSessions {
    /// How many sessions were ended (for the own account the current one included).
    pub ended: u64,
    /// How many API tokens were revoked with them, with what they made (`revoke_tokens=true`;
    /// otherwise 0: the tokens stay).
    pub revoked_tokens: u64,
    /// How many edit links of texts of the account ended with them (`end_edit_links=true`; otherwise 0: the links stay).
    pub ended_edit_links: u64,
}

/// Adds the headers that delete both cookies.
pub(crate) fn clear_cookies(response: &mut Response) {
    append_cookie(response.headers_mut(), &SESSION_COOKIE.clear());
    append_cookie(response.headers_mut(), &CSRF_COOKIE.clear());
}

/// The session state of an existing session with its CSRF token (after a login, also by
/// `crate::accounts`).
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn describe(
    session: &Session,
    csrf: &Token,
    timeouts: Timeouts,
    now: i64,
) -> Result<SessionState, Problem> {
    Ok(SessionState {
        authenticated: true,
        csrf_token: csrf.to_hex(),
        user: Some(SessionUser {
            login: session.user.login.clone(),
            role: session.user.role,
            kind: session.user.kind,
        }),
        session: Some(SessionTimes {
            created_at: rfc3339(session.created_at)?,
            idle_expires_at: rfc3339(session.last_seen_at.saturating_add(timeouts.idle_ms))?,
            absolute_expires_at: rfc3339(session.created_at.saturating_add(timeouts.absolute_ms))?,
            step_up_expires_at: fresh_until(session.created_at, session.stepped_up_at, now)
                .map(rfc3339)
                .transpose()?,
        }),
        recovery_codes_remaining: None,
        second_factor_setup_required: session.hold.lacks_factor(),
        second_factor_overdue: session.hold == Hold::Locked,
    })
}

pub(crate) fn no_session() -> Problem {
    Problem::with_detail(ProblemKind::Unauthenticated, "there is no session")
}

async fn session_state(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let authentication = Authentication::of(&parts);
    let mut session = authentication.session();
    let reusable = csrf_cookie(&parts.headers)
        .filter(|token| session.is_none_or(|session| bound_to(token, session)));
    let (token, fresh) = match reusable {
        Some(token) => (token, false),
        None => (new_token()?, true),
    };
    // A fresh token is kept (bound to the session, set as a cookie) only when the request may
    // bind one: a cross-site navigation carries the Lax session cookie but not the Strict CSRF
    // cookie, and must not be able to replace the token the user's open tabs use (#135).
    let keep = fresh && may_bind_csrf(&parts.headers);
    if let (true, Some(bound)) = (keep, session) {
        let id = bound.id;
        let hash = token_hash(&token);
        // It waits for the write lock: a token that is not bound would fail at every write of the
        // page (ADR 0005, #357).
        match state
            .db_as(&authentication, move |db| db.set_session_csrf(id, &hash))
            .await
        {
            Ok(_bound) => {}
            // The session ended since the request was authenticated: the client has none.
            Err(ended) if ended.kind() == ProblemKind::Unauthenticated => session = None,
            Err(other) => return Err(other),
        }
    }
    let body = match session {
        None => SessionState {
            authenticated: false,
            csrf_token: token.to_hex(),
            user: None,
            session: None,
            recovery_codes_remaining: None,
            second_factor_setup_required: false,
            second_factor_overdue: false,
        },
        Some(session) => describe(session, &token, state.auth().timeouts, state.now_millis())?,
    };
    let mut response = Json(body).into_response();
    if keep {
        append_cookie(response.headers_mut(), &CSRF_COOKIE.set(&token, None));
    }
    Ok(response)
}

/// `GET /api/v1/auth/session`.
#[utoipa::path(
    get,
    path = "/api/v1/auth/session",
    tag = "auth",
    operation_id = "getSession",
    responses(
        (status = 200, description = "Who the client is, and the CSRF token for writes (sets the CSRF cookie when needed)", body = SessionState),
    ),
)]
pub async fn get_session(State(state): State<AppState>, request: Request<Body>) -> Response {
    session_state(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn end_session(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let caller = Authentication::of(&parts);
    let session = caller.session().cloned().ok_or_else(no_session)?;
    let now = state.now_millis();
    let _ended = state
        .db_as(&caller, move |db| db.end_session(session.id, now))
        .await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    clear_cookies(&mut response);
    Ok(response)
}

/// `DELETE /api/v1/auth/session` (logout).
#[utoipa::path(
    delete,
    path = "/api/v1/auth/session",
    tag = "auth",
    operation_id = "deleteSession",
    params(
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions; the generated client adds it when given `csrfToken`)"),
    ),
    responses(
        (status = 204, description = "The session has ended; both cookies are deleted"),
        (status = 401, description = "There is no session", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_session(State(state): State<AppState>, request: Request<Body>) -> Response {
    end_session(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn end_all_sessions(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let caller = Authentication::of(&parts);
    let session = caller.session().cloned().ok_or_else(no_session)?;
    let query = SessionsQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    // Signing out harms nobody. This would, and whoever holds a session of a locked account has proved too little for it (ADR 0080).
    if session.hold == Hold::Locked && (query.revoke_tokens || query.end_edit_links) {
        return Err(Problem::factor_overdue());
    }
    let now = state.now_millis();
    let user_id = session.user.id;
    let counts = state.clone();
    let along = along(query);
    let ended = state
        .db_as(&caller, move |db| {
            let (who, credential) = (actor(user_id), session_actor(user_id));
            let ended =
                db.sign_out_everywhere(user_id, along, (Some(&who), Some(&credential)), now)?;
            // Whoever made wrong attempts from one of them is out; the owner's next session starts
            // clean. In here, because this runs to its end also when the client hangs up (#342).
            counts.accounts().throttles().forget_sessions(user_id);
            Ok(ended)
        })
        .await?;
    let mut response = Json(ended_document(&ended)).into_response();
    clear_cookies(&mut response);
    Ok(response)
}

/// `DELETE /api/v1/auth/sessions` (logout everywhere).
#[utoipa::path(
    delete,
    path = "/api/v1/auth/sessions",
    tag = "auth",
    operation_id = "deleteSessions",
    params(
        ("revoke_tokens" = Option<bool>, Query, description = "`true`: also revoke every API token of the account and what they made (default: the tokens stay)"),
        ("end_edit_links" = Option<bool>, Query, description = "`true`: also end every edit link of the texts of the account (default: the links stay). Those to texts of service accounts stay in any case"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions; the generated client adds it when given `csrfToken`)"),
    ),
    responses(
        (status = 200, description = "Every session of the account has ended (and with `revoke_tokens=true` every API token is revoked, with `end_edit_links=true` every edit link has ended); both cookies are deleted", body = EndedSessions),
        (status = 400, description = "Malformed or unknown query parameter", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "There is no session", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Origin or CSRF check failed, or the account is locked because its time to set up a second factor is over and the request asks for more than ending the sessions (second-factor-overdue)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_sessions(State(state): State<AppState>, request: Request<Body>) -> Response {
    end_all_sessions(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debug_output_of_a_session_state_has_no_csrf_token() {
        let state = SessionState {
            authenticated: true,
            csrf_token: "5".repeat(64),
            user: None,
            session: None,
            recovery_codes_remaining: Some(9),
            second_factor_setup_required: true,
            second_factor_overdue: false,
        };
        assert_eq!(
            format!("{state:?}"),
            "SessionState { authenticated: true, user: None, session: None, recovery_codes_remaining: Some(9), second_factor_setup_required: true, second_factor_overdue: false, .. }"
        );
    }

    #[tokio::test]
    async fn the_handlers_still_refuse_a_request_without_a_session() {
        // The route guard turns anonymous clients away before the handlers run; the handlers
        // do not rely on it for the type they need.
        let state = crate::state::tests::state();
        let one = end_session(&state, Request::new(Body::empty()))
            .await
            .unwrap_err();
        let all = end_all_sessions(&state, Request::new(Body::empty()))
            .await
            .unwrap_err();
        for problem in [one, all] {
            assert_eq!(problem.kind(), ProblemKind::Unauthenticated);
            assert_eq!(
                problem.body().detail.as_deref(),
                Some("there is no session")
            );
        }
    }
}
