//! The routes of API tokens and service accounts (A-08, ADR 0023). The rules live in
//! [`crate::tokens`]; who may call each route is declared with it in `crate::server`:
//!
//! - `/api/v1/tokens[/{name}]`: the caller's own tokens. Reading needs `tokens:read`, revoking
//!   `tokens:write`; creating, changing and rotating need `tokens:write` and, for a browser
//!   session, a fresh step-up (`Requirement::Issue`, ADR 0020); a token passes with the scope.
//! - `/api/v1/admin/tokens` and `/api/v1/admin/users/{login}/tokens[/{name}]`: every account's
//!   tokens with `admin:tokens:read` / `admin:tokens:write`; issuing only for service accounts.
//! - `/api/v1/admin/service-accounts[/{login}]`: service accounts with `admin:users:read` /
//!   `admin:users:write`; a `PUT` also needs a fresh step-up of a browser session, because a higher role
//!   wakes tokens (`Requirement::Issue`, ADR 0046).
//!
//! - `DELETE /api/v1/tokens` and `DELETE /api/v1/admin/users/{login}/tokens`: revoke every
//!   token of the caller's account, or of the named account (`tokens:write`,
//!   `admin:tokens:write`), with everything those tokens made (ADR 0023 addendum, #299).
//!
//! Every write follows the resource conventions: `If-Match` / `If-None-Match`, `?dry_run=true`,
//! RFC 9457 problems. The secret appears only in the answer that created or rotated a token.
//! Every write runs only while the session or token that sent it still holds
//! ([`AppState::db_as`], 401 otherwise).
//! Every write records its credential in the audit log: `user:<id>/session` or
//! `user:<id>/token:<token id>` ([`Authentication::actor`]).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::ETAG;
use axum::http::request::Parts;
use axum::http::{HeaderValue, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use stuffcloud_core::api_token::{ServiceAccountSpec, TokenSpec};
use stuffcloud_db::{User, WriteContext};

use crate::access::{Refused, note_refused_write};
use crate::auth::Authentication;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    WriteChange, parse_document, preconditions, read_body, require_json, write_query,
};
use crate::state::AppState;
use crate::tokens::{
    self, Grantor, Owner, ServiceAccountDocument, ServiceAccountList, ServiceAccountWritten,
    TokenDocument, TokenList, TokenRequest, TokenRotated, TokenWritten, TokensRevoked, new_secret,
};

/// The caller's tokens below `/api/v1`.
pub const TOKENS_PATH: &str = "/tokens";
/// One of the caller's tokens below `/api/v1`.
pub const TOKEN_PATH: &str = "/tokens/{name}";
/// The rotation of one of the caller's tokens below `/api/v1`.
pub const TOKEN_ROTATE_PATH: &str = "/tokens/{name}/rotate";
/// Every account's tokens below `/api/v1`.
pub const ADMIN_TOKENS_PATH: &str = "/admin/tokens";
/// The tokens of one account below `/api/v1`.
pub const USER_TOKENS_PATH: &str = "/admin/users/{login}/tokens";
/// One token of one account below `/api/v1`.
pub const USER_TOKEN_PATH: &str = "/admin/users/{login}/tokens/{name}";
/// The rotation of one token of one account below `/api/v1`.
pub const USER_TOKEN_ROTATE_PATH: &str = "/admin/users/{login}/tokens/{name}/rotate";
/// The service accounts below `/api/v1`.
pub const SERVICE_ACCOUNTS_PATH: &str = "/admin/service-accounts";
/// One service account below `/api/v1`.
pub const SERVICE_ACCOUNT_PATH: &str = "/admin/service-accounts/{login}";

/// The account behind a request (the guard admits only requests with one).
pub(crate) fn caller(parts: &Parts) -> Result<User, Problem> {
    Authentication::of(parts).user().cloned().ok_or_else(|| {
        Problem::with_detail(
            ProblemKind::Unauthenticated,
            "this needs a login or an API token",
        )
    })
}

/// A JSON answer with an `ETag` header.
pub(crate) fn with_etag(status: StatusCode, body: impl serde::Serialize, etag: &str) -> Response {
    let mut response = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(etag) {
        let _previous = response.headers_mut().insert(ETAG, value);
    }
    response
}

/// The answer to a write of a token or a service account: `result` and `dry_run` of the document
/// `written` decide between 201 (a real create) and 200, and `etag` is the entity tag of the
/// resource after the write (`None`: it is gone).
pub(crate) fn written_response(
    result: WriteChange,
    dry_run: bool,
    etag: Option<String>,
    written: impl serde::Serialize,
) -> Response {
    let status = if result == WriteChange::Created && !dry_run {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    match etag {
        Some(etag) => with_etag(status, written, &etag),
        None => (status, Json(written)).into_response(),
    }
}

/// [`written_response`] for a token.
fn token_response(written: TokenWritten) -> Response {
    let etag = written
        .resource
        .as_ref()
        .map(|token| token.meta.etag.clone());
    written_response(written.result, written.dry_run, etag, written)
}

/// [`written_response`] for a service account.
fn service_response(written: ServiceAccountWritten) -> Response {
    let etag = written
        .resource
        .as_ref()
        .map(|account| account.meta.etag.clone());
    written_response(written.result, written.dry_run, etag, written)
}

/// The context of a write by the caller of `parts`: the audit actor names the account and the
/// credential it used (a session or an API token, #299).
pub(crate) fn write_context(state: &AppState, parts: &Parts) -> Result<WriteContext, Problem> {
    let dry_run = write_query(parts).map(|query| query.dry_run);
    // Who is asking is said first.
    write_context_with(state, parts, false).and_then(|ctx| {
        Ok(WriteContext {
            dry_run: dry_run?,
            ..ctx
        })
    })
}

/// The same for a route that reads its query string itself.
pub(crate) fn write_context_with(
    state: &AppState,
    parts: &Parts,
    dry_run: bool,
) -> Result<WriteContext, Problem> {
    let actor = Authentication::of(parts).actor().ok_or_else(|| {
        Problem::with_detail(
            ProblemKind::Unauthenticated,
            "this needs a login or an API token",
        )
    })?;
    Ok(WriteContext {
        now: state.now_millis(),
        actor: Some(actor),
        dry_run,
    })
}

/// Runs a token operation on the blocking pool.
pub(crate) async fn run<T, F>(state: &AppState, operation: F) -> Result<T, Problem>
where
    T: Send + 'static,
    F: FnOnce(&stuffcloud_db::Database) -> Result<T, Problem> + Send + 'static,
{
    state.db(move |db| Ok(operation(db))).await?
}

/// Runs a write of the request `parts` on the blocking pool, while its session or token still
/// holds ([`AppState::db_as`]). A refusal that the operation marks ([`Problem::refused_by`]) is counted
/// and audited in the same job, so also for a dry run and a client that hung up (#367).
pub(crate) async fn write<T, F>(state: &AppState, parts: &Parts, operation: F) -> Result<T, Problem>
where
    T: Send + 'static,
    F: FnOnce(&stuffcloud_db::Database) -> Result<T, Problem> + Send + 'static,
{
    let caller = Authentication::of(parts);
    let refused = Refused::of(&caller);
    let in_job = state.clone();
    state
        .db_as(&caller, move |db| {
            let outcome = operation(db);
            if let (Some(refused), Err(problem)) = (&refused, &outcome)
                && let Some(rule) = problem.refusal()
            {
                // With the plain handle: that of the caller would refuse the row of a token that
                // ended meanwhile.
                note_refused_write(&in_job, &in_job.database(), refused, rule);
            }
            Ok(outcome)
        })
        .await?
}

fn reply<T: serde::Serialize>(result: Result<T, Problem>) -> Response {
    match result {
        Ok(body) => Json(body).into_response(),
        Err(problem) => problem.into_response(),
    }
}

async fn list_inner(state: &AppState, owner: Option<Owner>) -> Result<TokenList, Problem> {
    let now = state.now_millis();
    run(state, move |db| {
        tokens::list_tokens(db, owner.as_ref(), now)
    })
    .await
}

async fn get_inner(state: &AppState, owner: Owner, name: String) -> Result<Response, Problem> {
    let now = state.now_millis();
    let document: TokenDocument =
        run(state, move |db| tokens::read_token(db, &owner, &name, now)).await?;
    let etag = document.meta.etag.clone();
    Ok(with_etag(StatusCode::OK, document, &etag))
}

async fn put_inner(
    state: &AppState,
    owner: Option<String>,
    name: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let user = caller(&parts)?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(body, state.limits().max_body_bytes).await?;
    let spec: TokenSpec = parse_document(&bytes)?;
    let request = TokenRequest {
        grantor: Grantor::of(&Authentication::of(&parts), ctx.now),
        owner: owner.map_or(Owner::Caller(user), Owner::Login),
        name,
        preconditions,
        ctx,
    };
    let secret = new_secret()?;
    let written = write(state, &parts, move |db| {
        tokens::put_token(db, &request, &spec, &secret)
    })
    .await?;
    if written.secret.is_some() {
        state.live_tokens().discard().await;
    }
    Ok(token_response(written))
}

async fn rotate_inner(
    state: &AppState,
    owner: Option<String>,
    name: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let user = caller(&parts)?;
    let ctx = write_context(state, &parts)?;
    let request = TokenRequest {
        grantor: Grantor::of(&Authentication::of(&parts), ctx.now),
        owner: owner.map_or(Owner::Caller(user), Owner::Login),
        name,
        preconditions: preconditions(&parts.headers)?,
        ctx,
    };
    let secret = new_secret()?;
    let rotated: TokenRotated = write(state, &parts, move |db| {
        tokens::rotate_token(db, &request, &secret)
    })
    .await?;
    if rotated.secret.is_some() {
        state.live_tokens().discard().await;
    }
    let etag = rotated.resource.meta.etag.clone();
    Ok(with_etag(StatusCode::OK, rotated, &etag))
}

async fn revoke_inner(
    state: &AppState,
    owner: Option<String>,
    name: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let user = caller(&parts)?;
    let ctx = write_context(state, &parts)?;
    let request = TokenRequest {
        grantor: Grantor::of(&Authentication::of(&parts), ctx.now),
        owner: owner.map_or(Owner::Caller(user), Owner::Login),
        name,
        preconditions: preconditions(&parts.headers)?,
        ctx,
    };
    let written = write(state, &parts, move |db| tokens::revoke_token(db, &request)).await?;
    Ok(token_response(written))
}

async fn revoke_all_inner(
    state: &AppState,
    owner: Option<String>,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let user = caller(&parts)?;
    let ctx = write_context(state, &parts)?;
    let owner = owner.map_or(Owner::Caller(user), Owner::Login);
    let revoked: TokensRevoked = write(state, &parts, move |db| {
        tokens::revoke_all_tokens(db, &owner, &ctx)
    })
    .await?;
    Ok(Json(revoked).into_response())
}

/// `GET /api/v1/tokens`.
#[utoipa::path(
    get,
    path = "/api/v1/tokens",
    tag = "tokens",
    operation_id = "listTokens",
    responses(
        (status = 200, description = "The caller's live tokens (never their secrets)", body = TokenList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission tokens:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_own_tokens(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    match caller(&parts) {
        Ok(user) => reply(list_inner(&state, Some(Owner::Caller(user))).await),
        Err(problem) => problem.into_response(),
    }
}

/// `DELETE /api/v1/tokens`.
#[utoipa::path(
    delete,
    path = "/api/v1/tokens",
    tag = "tokens",
    operation_id = "revokeAllTokens",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be revoked, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Every token of the caller's account is revoked, with everything those tokens made (or a dry run); none is fine, the list is then empty. The token that made the request is among them: its secret is refused from the next request on", body = TokensRevoked),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission tokens:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn revoke_all_own_tokens(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    revoke_all_inner(&state, None, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/tokens/{name}`.
#[utoipa::path(
    get,
    path = "/api/v1/tokens/{name}",
    tag = "tokens",
    operation_id = "getToken",
    params(("name" = String, Path, description = "The token's name")),
    responses(
        (status = 200, description = "The token (never its secret)", body = TokenDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission tokens:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No live token has this name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_own_token(
    State(state): State<AppState>,
    Path(name): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let result = match caller(&parts) {
        Ok(user) => get_inner(&state, Owner::Caller(user), name).await,
        Err(problem) => Err(problem),
    };
    result.unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/tokens/{name}`.
#[utoipa::path(
    put,
    path = "/api/v1/tokens/{name}",
    tag = "tokens",
    operation_id = "putToken",
    params(
        ("name" = String, Path, description = "The token's name: 1 to 64 of a-z, 0-9, '.', '_', '-', starting with a letter or digit"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing (no secret is made)"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = TokenSpec, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run); no secret. A change that narrows the token revokes the children it no longer covers and what they made (`cascaded`)", body = TokenWritten),
        (status = 201, description = "Created; the secret is shown only now. The account's expired tokens are deleted, with any live token they had made (`cascaded`)", body = TokenWritten),
        (status = 400, description = "Malformed body, header, query or name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks tokens:write, asks for scopes it does not have itself, changes a token it did not make (a token changes only itself and the tokens it made), the session needs a fresh step-up (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account holds the most tokens it may (limit-reached)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed (unknown scopes, a scope beyond the owner's role, an expiry in the past, an admin scope without an expiry or beyond the maximum, a later expiry than the issuing token's)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_own_token(
    State(state): State<AppState>,
    Path(name): Path<String>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, None, name, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/tokens/{name}`.
#[utoipa::path(
    delete,
    path = "/api/v1/tokens/{name}",
    tag = "tokens",
    operation_id = "revokeToken",
    params(
        ("name" = String, Path, description = "The token's name"),
        ("dry_run" = Option<bool>, Query, description = "Report what would be revoked, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Revoke only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Revoked (or a dry run); the secret is refused from the next request on, and so are the tokens it made (`cascaded`)", body = TokenWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission tokens:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No live token has this name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn revoke_own_token(
    State(state): State<AppState>,
    Path(name): Path<String>,
    request: Request<Body>,
) -> Response {
    revoke_inner(&state, None, name, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/tokens/{name}/rotate`.
#[utoipa::path(
    post,
    path = "/api/v1/tokens/{name}/rotate",
    tag = "tokens",
    operation_id = "rotateToken",
    params(
        ("name" = String, Path, description = "The token's name"),
        ("dry_run" = Option<bool>, Query, description = "Check and report, change nothing (no secret is made)"),
        ("If-Match" = Option<String>, Header, description = "Rotate only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Rotated: the new secret is shown only now, the old one stopped working, and the tokens it made are revoked (`cascaded`)", body = TokenRotated,
            headers(("ETag" = String, description = "Strong entity tag (a rotation keeps it)"))),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks tokens:write or a scope of the token, rotates a token it did not make (a token rotates only itself and the tokens it made), the session needs a fresh step-up (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No live token has this name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed, or the token changed during the rotation", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "The token no longer meets the rules (for example a lower maximum for admin scopes): change it first", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn rotate_own_token(
    State(state): State<AppState>,
    Path(name): Path<String>,
    request: Request<Body>,
) -> Response {
    rotate_inner(&state, None, name, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/admin/tokens`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/tokens",
    tag = "admin",
    operation_id = "listAllTokens",
    responses(
        (status = 200, description = "Every account's live tokens (never their secrets)", body = TokenList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:tokens:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_all_tokens(State(state): State<AppState>) -> Response {
    reply(list_inner(&state, None).await)
}

/// `GET /api/v1/admin/users/{login}/tokens`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{login}/tokens",
    tag = "admin",
    operation_id = "listUserTokens",
    params(("login" = String, Path, description = "The account's login name")),
    responses(
        (status = 200, description = "The account's live tokens (never their secrets)", body = TokenList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:tokens:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No account has this login name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_user_tokens(
    State(state): State<AppState>,
    Path(login): Path<String>,
) -> Response {
    reply(list_inner(&state, Some(Owner::Login(login))).await)
}

/// `DELETE /api/v1/admin/users/{login}/tokens`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/users/{login}/tokens",
    tag = "admin",
    operation_id = "revokeAllUserTokens",
    params(
        ("login" = String, Path, description = "The account's login name"),
        ("dry_run" = Option<bool>, Query, description = "Report what would be revoked, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Every token of the account is revoked, with everything those tokens made, also for other accounts (or a dry run); none is fine, the list is then empty", body = TokensRevoked),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:tokens:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No account has this login name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn revoke_all_user_tokens(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    revoke_all_inner(&state, Some(login), request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/admin/users/{login}/tokens/{name}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/users/{login}/tokens/{name}",
    tag = "admin",
    operation_id = "getUserToken",
    params(
        ("login" = String, Path, description = "The account's login name"),
        ("name" = String, Path, description = "The token's name"),
    ),
    responses(
        (status = 200, description = "The token (never its secret)", body = TokenDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:tokens:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such account or live token", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_user_token(
    State(state): State<AppState>,
    Path((login, name)): Path<(String, String)>,
) -> Response {
    get_inner(&state, Owner::Login(login), name)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/admin/users/{login}/tokens/{name}`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/users/{login}/tokens/{name}",
    tag = "admin",
    operation_id = "putUserToken",
    params(
        ("login" = String, Path, description = "The login name of a service account"),
        ("name" = String, Path, description = "The token's name: 1 to 64 of a-z, 0-9, '.', '_', '-', starting with a letter or digit"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing (no secret is made)"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = TokenSpec, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run); no secret. A change that narrows the token revokes the children it no longer covers and what they made (`cascaded`)", body = TokenWritten),
        (status = 201, description = "Created; the secret is shown only now. The account's expired tokens are deleted, with any live token they had made (`cascaded`)", body = TokenWritten),
        (status = 400, description = "Malformed body, header, query or name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks admin:tokens:write, asks for scopes it does not have itself, changes a token it did not make (a token changes only itself and the tokens it made), the account is a person's, the session needs a fresh step-up (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No account has this login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account holds the most tokens it may (limit-reached)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_user_token(
    State(state): State<AppState>,
    Path((login, name)): Path<(String, String)>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, Some(login), name, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/admin/users/{login}/tokens/{name}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/users/{login}/tokens/{name}",
    tag = "admin",
    operation_id = "revokeUserToken",
    params(
        ("login" = String, Path, description = "The account's login name"),
        ("name" = String, Path, description = "The token's name"),
        ("dry_run" = Option<bool>, Query, description = "Report what would be revoked, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Revoke only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Revoked (or a dry run), with the tokens it made (`cascaded`)", body = TokenWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:tokens:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such account or live token", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn revoke_user_token(
    State(state): State<AppState>,
    Path((login, name)): Path<(String, String)>,
    request: Request<Body>,
) -> Response {
    revoke_inner(&state, Some(login), name, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/admin/users/{login}/tokens/{name}/rotate`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/users/{login}/tokens/{name}/rotate",
    tag = "admin",
    operation_id = "rotateUserToken",
    params(
        ("login" = String, Path, description = "The login name of a service account"),
        ("name" = String, Path, description = "The token's name"),
        ("dry_run" = Option<bool>, Query, description = "Check and report, change nothing (no secret is made)"),
        ("If-Match" = Option<String>, Header, description = "Rotate only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Rotated: the new secret is shown only now, and the tokens it made are revoked (`cascaded`)", body = TokenRotated,
            headers(("ETag" = String, description = "Strong entity tag (a rotation keeps it)"))),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks admin:tokens:write or a scope of the token, rotates a token it did not make (a token rotates only itself and the tokens it made), the account is a person's, the session needs a fresh step-up (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such account or live token", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed, or the token changed during the rotation", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "The token no longer meets the rules: change it first", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn rotate_user_token(
    State(state): State<AppState>,
    Path((login, name)): Path<(String, String)>,
    request: Request<Body>,
) -> Response {
    rotate_inner(&state, Some(login), name, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/admin/service-accounts`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/service-accounts",
    tag = "admin",
    operation_id = "listServiceAccounts",
    responses(
        (status = 200, description = "Every service account", body = ServiceAccountList),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_service_accounts(State(state): State<AppState>) -> Response {
    reply(run(&state, tokens::list_service_accounts).await)
}

/// `GET /api/v1/admin/service-accounts/{login}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/service-accounts/{login}",
    tag = "admin",
    operation_id = "getServiceAccount",
    params(("login" = String, Path, description = "The service account's login name")),
    responses(
        (status = 200, description = "The service account", body = ServiceAccountDocument,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No service account has this login name", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_service_account(
    State(state): State<AppState>,
    Path(login): Path<String>,
) -> Response {
    let result = run(&state, move |db| {
        tokens::read_service_account(db, &login)
            .and_then(|account| tokens::service_document(&account))
    })
    .await;
    match result {
        Ok(document) => {
            let etag = document.meta.etag.clone();
            with_etag(StatusCode::OK, document, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_service_inner(
    state: &AppState,
    login: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(body, state.limits().max_body_bytes).await?;
    let spec: ServiceAccountSpec = parse_document(&bytes)?;
    let written: ServiceAccountWritten = write(state, &parts, move |db| {
        tokens::put_service_account(db, &login, spec, &preconditions, &ctx)
    })
    .await?;
    Ok(service_response(written))
}

/// `PUT /api/v1/admin/service-accounts/{login}`.
#[utoipa::path(
    put,
    path = "/api/v1/admin/service-accounts/{login}",
    tag = "admin",
    operation_id = "putServiceAccount",
    params(
        ("login" = String, Path, description = "The service account's login name"),
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = ServiceAccountSpec, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = ServiceAccountWritten),
        (status = 201, description = "Created", body = ServiceAccountWritten),
        (status = 400, description = "Malformed body, header, query or login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:write, the browser session needs a step-up first (step-up-required), or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "A person's account has this login name (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_service_account(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    put_service_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn delete_service_inner(
    state: &AppState,
    login: String,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let files = state.hosting().site_files();
    let written: ServiceAccountWritten = write(state, &parts, move |db| {
        tokens::delete_service_account(db, &login, &preconditions, files, &ctx)
    })
    .await?;
    Ok(service_response(written))
}

/// `DELETE /api/v1/admin/service-accounts/{login}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/service-accounts/{login}",
    tag = "admin",
    operation_id = "deleteServiceAccount",
    params(
        ("login" = String, Path, description = "The service account's login name"),
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Deleted with every token of the account (or a dry run)", body = ServiceAccountWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No service account has this login name", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account still has sites (stranded-sites, with the list of them): delete them first. Or files of its deleted sites are still on the server while hosting is switched off (site-files-remain)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_service_account(
    State(state): State<AppState>,
    Path(login): Path<String>,
    request: Request<Body>,
) -> Response {
    delete_service_inner(&state, login, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
