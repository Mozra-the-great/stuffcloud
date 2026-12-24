//! The names of deleted sites that are held for their last owner, for an admin (#457, ADR 0047 addendum):
//! `/api/v1/zones/{domain}/held-names`, and what `stuffcloud-app zone held-names` and `zone release-name` share
//! with it.
//!
//! - The list belongs to a zone: a name is held below a site base, and without a zone there nobody could take it.
//! - Reading needs `admin:zones:read`, releasing `admin:zones:write`. A release is in the audit log with the address.
//! - A former address of the app is held too, but not released here; it is among `derived_names` of the zone.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::held_name::HeldNameQuery;
use stuffcloud_db::{Database, OwnedHold, WriteContext, ZONE_KIND};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{not_found, rfc3339};
use crate::state::AppState;
use crate::token_api::{run, write, write_context};
use crate::zones::{ZoneKey, known};

/// The held names of a zone below `/api/v1`.
pub const HELD_NAMES_PATH: &str = "/zones/{domain}/held-names";
/// One of them below `/api/v1`.
pub const HELD_NAME_PATH: &str = "/zones/{domain}/held-names/{name}";

/// The key in the path of a held name.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub struct HeldNameKey {
    /// The domain of the zone in lower case.
    #[param(example = "example.org")]
    pub domain: String,
    /// The name.
    #[param(example = "garden")]
    pub name: String,
}

/// The name of a deleted site that only its last owner can take for now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HeldNameDocument {
    /// The name.
    #[schema(example = "garden")]
    pub name: String,
    /// Where the site was.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// The login name of the account that can take it; absent when that account is deleted, then nobody can.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "alice")]
    pub owner: Option<String>,
    /// From when on everybody can take it (RFC 3339, UTC).
    pub held_until: String,
}

impl HeldNameDocument {
    pub(crate) fn new(hold: OwnedHold) -> Result<Self, Problem> {
        Ok(Self {
            held_until: rfc3339(hold.held_until)?,
            name: hold.name,
            address: hold.address,
            owner: hold.owner,
        })
    }
}

/// `GET /api/v1/zones/{domain}/held-names`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HeldNameList {
    /// The held names, in order.
    pub held_names: Vec<HeldNameDocument>,
    /// The value of `after` for the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// The answer to a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HeldNameReleased {
    /// Whether this was a dry run (then the name is still held).
    pub dry_run: bool,
    /// The name as it was held; everybody can take it now.
    pub released: HeldNameDocument,
}

/// A page of the held names of a zone.
///
/// # Errors
///
/// 404 for an unknown zone, 500.
pub(crate) fn list(
    db: &Database,
    domain: &str,
    query: &HeldNameQuery,
    now: i64,
) -> Result<HeldNameList, Problem> {
    let page = db
        .held_names(&known(domain)?, query, now)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| not_found(ZONE_KIND, domain))?;
    Ok(HeldNameList {
        held_names: page
            .names
            .into_iter()
            .map(HeldNameDocument::new)
            .collect::<Result<_, _>>()?,
        next: page.next,
    })
}

/// Lets everybody take a held name.
///
/// # Errors
///
/// 404 for an unknown zone and for a name that is not held, 500.
pub(crate) fn release(
    db: &Database,
    domain: &str,
    name: &str,
    ctx: &WriteContext,
) -> Result<HeldNameReleased, Problem> {
    let released = db
        .release_name(&known(domain)?, name, ctx)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| {
            Problem::with_detail(
                ProblemKind::NotFound,
                format!("the name {name:?} is not held in a zone {domain:?}"),
            )
        })?;
    Ok(HeldNameReleased {
        dry_run: ctx.dry_run,
        released: HeldNameDocument::new(released)?,
    })
}

/// `GET /api/v1/zones/{domain}/held-names`.
#[utoipa::path(
    get,
    path = "/api/v1/zones/{domain}/held-names",
    tag = "zones",
    operation_id = "listHeldNames",
    params(
        ZoneKey,
        ("limit" = Option<u16>, Query, description = "Names on the page, 1 to 200 (default 50)"),
        ("after" = Option<String>, Query, description = "Continue after this name (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of the names of deleted sites that are held for their last owner, by name", body = HeldNameList),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_held_names(
    State(state): State<AppState>,
    Path(key): Path<ZoneKey>,
    request: Request<Body>,
) -> Response {
    let query = match HeldNameQuery::parse(request.uri().query()) {
        Ok(query) => query,
        Err(error) => {
            return Problem::with_detail(ProblemKind::BadRequest, error.to_string())
                .into_response();
        }
    };
    let now = state.now_millis();
    match run(&state, move |db| list(db, &key.domain, &query, now)).await {
        Ok(page) => axum::Json(page).into_response(),
        Err(problem) => problem.into_response(),
    }
}

async fn release_inner(
    state: &AppState,
    key: HeldNameKey,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let ctx = write_context(state, &parts)?;
    let released = write(state, &parts, move |db| {
        release(db, &key.domain, &key.name, &ctx)
    })
    .await?;
    Ok(axum::Json(released).into_response())
}

/// `DELETE /api/v1/zones/{domain}/held-names/{name}`.
#[utoipa::path(
    delete,
    path = "/api/v1/zones/{domain}/held-names/{name}",
    tag = "zones",
    operation_id = "releaseHeldName",
    params(
        HeldNameKey,
        ("dry_run" = Option<bool>, Query, description = "Report what would be released, change nothing"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Everybody can take the name now (or could, after a dry run)", body = HeldNameReleased),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone, or the name is not held there", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn release_held_name(
    State(state): State<AppState>,
    Path(key): Path<HeldNameKey>,
    request: Request<Body>,
) -> Response {
    release_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
