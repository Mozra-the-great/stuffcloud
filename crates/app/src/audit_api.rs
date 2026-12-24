//! The audit log for an admin (A-09, ADR 0035, SPEC 6): `GET /api/v1/admin/audit` with
//! `admin:audit:read`, and the same on the host with `stuffcloud-app audit list`.
//!
//! It shows what a row holds and nothing more: internal ids, fixed names and times. Whose id it is
//! says `GET /api/v1/admin/users`, which has a permission of its own. There is no route that writes,
//! changes or deletes a row; old ones go by age alone ([`crate::maintenance`]).

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::audit::AuditQuery;
use stuffcloud_db::{AuditEntry, Database};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::rfc3339;
use crate::state::AppState;
use crate::token_api::run;

/// The audit log below `/api/v1`.
pub const AUDIT_PATH: &str = "/admin/audit";

/// A row of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AuditRow {
    /// Row id; a later row has a higher one.
    pub id: i64,
    /// When it was written (RFC 3339, UTC).
    pub at: String,
    /// Who acted: `user:<id>`, with `/session` or `/token:<id>` when that is known, `/provider` for a
    /// role that a login through the provider set, or `bootstrap`. Absent: the operator on the host, the
    /// app itself, or a request nobody was signed in for (somebody asked for a reset link).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// What happened, such as `updated` or `user.disabled`.
    pub action: String,
    /// What it happened to: the kind of the object.
    pub kind: String,
    /// The key of the object: an internal id, or the name of a settings group.
    pub key: String,
    /// `resource` (a resource changed) or `security` (logins, sessions, credentials, roles,
    /// refusals).
    pub category: String,
    /// The value before a change of a role or a state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The value after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// A page of the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AuditList {
    /// The rows, newest first. A page can be short or empty although there are more: a request looks
    /// at 20000 rows at most. Only a missing `next` is the end.
    pub entries: Vec<AuditRow>,
    /// The value of `after` for the next page (older rows); absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
}

fn row(entry: AuditEntry) -> Result<AuditRow, Problem> {
    Ok(AuditRow {
        id: entry.id,
        at: rfc3339(entry.at)?,
        actor: entry.actor,
        action: entry.action,
        kind: entry.kind,
        key: entry.key,
        category: entry.category,
        before: entry.before,
        after: entry.after,
    })
}

/// A page of the rows that match `query`, see [`Database::audit_page`].
///
/// # Errors
///
/// 500 when the database fails.
pub fn list(db: &Database, query: &AuditQuery) -> Result<AuditList, Problem> {
    let page = db
        .audit_page(query)
        .map_err(|error| Problem::database(&error))?;
    Ok(AuditList {
        entries: page
            .entries
            .into_iter()
            .map(row)
            .collect::<Result<_, _>>()?,
        next: page.next,
    })
}

/// `GET /api/v1/admin/audit`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/audit",
    tag = "admin",
    operation_id = "listAuditLog",
    params(
        ("actor" = Option<String>, Query, description = "Only rows of this actor and of its sessions and tokens (`user:7`, `user:7/token:3`); `none`: rows without an actor"),
        ("action" = Option<String>, Query, description = "Only rows with this action, such as `user.disabled`"),
        ("kind" = Option<String>, Query, description = "Only rows about this kind of object, such as `user` or `settings`"),
        ("key" = Option<String>, Query, description = "Only rows about the object with this key"),
        ("category" = Option<String>, Query, description = "Only rows of this category: `resource` or `security`"),
        ("from" = Option<String>, Query, description = "Only rows from this time on (`2026-01-31T00:00:00Z`)"),
        ("until" = Option<String>, Query, description = "Only rows before this time"),
        ("limit" = Option<u16>, Query, description = "Rows on the page, 1 to 200 (default 50)"),
        ("after" = Option<i64>, Query, description = "Continue after the row with this id (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of the audit log, newest first; it can be short or empty and still have a `next`", body = AuditList),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:audit:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_audit_log(State(state): State<AppState>, request: Request<Body>) -> Response {
    let query = match AuditQuery::parse(request.uri().query()) {
        Ok(query) => query,
        Err(error) => {
            return Problem::with_detail(ProblemKind::BadRequest, error.to_string())
                .into_response();
        }
    };
    match run(&state, move |db| list(db, &query)).await {
        Ok(page) => Json(page).into_response(),
        Err(problem) => problem.into_response(),
    }
}
