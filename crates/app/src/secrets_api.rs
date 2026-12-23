//! The routes of the write-only secrets (#152, ADR 0010 addendum "write-only secrets").
//!
//! Setting, replacing and clearing a secret is a write of the resource it belongs to (for the SMTP
//! password `PUT /api/v1/settings/smtp`), with the requirement of that resource. Here is what
//! concerns all of them:
//!
//! - `GET /api/v1/admin/secrets`: whether a value can be stored and if not why, how many secrets are
//!   under which key, and which cannot be used. No value, ciphertext or key.
//! - `POST /api/v1/admin/secrets/rewrap`: encrypts every secret under the active key again. It shows
//!   nothing, changes no value and no entity tag, and can be repeated, so an API token with
//!   `admin:settings:write` may do it (a scheduled rotation).

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::response::{IntoResponse, Response};

use crate::auth::Authentication;
use crate::problem::{Problem, ProblemBody};
use crate::resource::{actor_of, write_query};
use crate::secrets::{RewrapError, RewrapResult, SecretsStatus, Stored, rewrap, status};
use crate::state::AppState;
use stuffcloud_db::{Database, WriteContext};

/// Route of the status below `/api/v1`.
pub const SECRETS_PATH: &str = "/admin/secrets";
/// Route of encrypting again below `/api/v1`.
pub const REWRAP_PATH: &str = "/admin/secrets/rewrap";

async fn status_inner(state: &AppState) -> Result<Response, Problem> {
    let stored = state.db(Stored::read).await?;
    Ok(Json(status(state.vault(), &stored)).into_response())
}

/// `GET /api/v1/admin/secrets`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/secrets",
    tag = "admin",
    operation_id = "getSecretsStatus",
    responses(
        (status = 200, description = "Whether secrets can be stored, how many are encrypted under which key, which are unavailable, and how the secrets of authenticator apps are stored; never a value or a key", body = SecretsStatus),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:read (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_secrets_status(State(state): State<AppState>) -> Response {
    status_inner(&state)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn rewrap_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let query = write_query(&parts)?;
    let ctx = WriteContext {
        now: state.now_millis(),
        actor: actor_of(&parts),
        dry_run: query.dry_run,
    };
    let vault = state.vault_handle();
    let outcome = state
        .db_as(&Authentication::of(&parts), move |db| {
            match rewrap(db, &vault, &ctx) {
                Ok(result) => Ok(Ok(result)),
                Err(RewrapError::Database(error)) => Err(error),
                Err(error) => Ok(Err(error)),
            }
        })
        .await?;
    let result: RewrapResult = outcome?;
    Ok(Json(result).into_response())
}

/// `POST /api/v1/admin/secrets/rewrap`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/secrets/rewrap",
    tag = "admin",
    operation_id = "rewrapSecrets",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be done, change nothing"),
    ),
    responses(
        (status = 200, description = "Every secret that opens is encrypted under the active key (or would be, in a dry run); safe to repeat", body = RewrapResult),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The instance has no usable secrets key (secrets-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn rewrap_secrets(State(state): State<AppState>, request: Request<Body>) -> Response {
    rewrap_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
