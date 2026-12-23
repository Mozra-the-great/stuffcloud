//! What changed lately about how the own account is logged in to (ADR 0040): `GET
//! /account/sign-in-changes` and `stuffcloud-app sign-in-changes <login>` give the same document.
//! The mails about the same changes are sent by [`crate::mail`].

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::sign_in_change::SignInChange;
use stuffcloud_db::RecordedChange;
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody};
use crate::resource::rfc3339;
use crate::second_factor::identity;
use crate::state::AppState;

/// Route of the changes below `/api/v1`.
pub const SIGN_IN_CHANGES_PATH: &str = "/account/sign-in-changes";

/// A change to a way the account is logged in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SignInChangeEntry {
    /// What changed.
    pub kind: SignInChange,
    /// When (RFC 3339, UTC).
    pub at: String,
}

/// `GET /api/v1/account/sign-in-changes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SignInChanges {
    /// The changes, newest first: the last few of each kind.
    pub changes: Vec<SignInChangeEntry>,
}

/// The document of the stored changes.
pub(crate) fn document(changes: Vec<RecordedChange>) -> Result<SignInChanges, Problem> {
    let changes = changes
        .into_iter()
        .map(|change| {
            Ok(SignInChangeEntry {
                kind: change.kind,
                at: rfc3339(change.at)?,
            })
        })
        .collect::<Result<_, Problem>>()?;
    Ok(SignInChanges { changes })
}

async fn list_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let (user, _session) = identity(&parts)?;
    let user_id = user.id;
    let changes = state.db(move |db| db.sign_in_changes(user_id)).await?;
    Ok(Json(document(changes)?).into_response())
}

/// `GET /api/v1/account/sign-in-changes`.
#[utoipa::path(
    get,
    path = "/api/v1/account/sign-in-changes",
    tag = "account",
    operation_id = "listSignInChanges",
    responses(
        (status = 200, description = "The last changes to the ways the account is logged in to (passkeys, the authenticator app, the recovery codes, the password), newest first, a few of each kind: what and when, nothing else", body = SignInChanges),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the scope account:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_sign_in_changes(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    list_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
