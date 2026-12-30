//! The names of deleted sites that are held for their last owner, for an admin (#457, ADR 0047 addendum):
//! `/api/v1/zones/{domain}/held-names`, and what `stuffcloud-app zone held-names` and `zone release-name` share
//! with it.
//!
//! - The list belongs to a zone: a name is held below a site base, and without a zone there nobody could take it. It does not
//!   count for the limit of its account then either (ADR 0055).
//! - Only the name of a site that was published for a day is held ([`stuffcloud_core::zone::name_hold`]), and that of one that was blocked or that
//!   open reports were about, which nobody can take (ADR 0082).
//! - Reading needs `admin:zones:read`, releasing `admin:zones:write`. A release is in the audit log with the address.
//! - A former address of the app is held too and in the same list (`former_app`). Its release needs a confirmation of its
//!   own (SF53, ADR 0052): whoever gets the name inherits what browsers and password managers keep for the old app.
//! - The address the app has now is never released.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::held_name::HeldNameQuery;
use stuffcloud_core::query::ReleaseQuery;
use stuffcloud_db::{Database, NameRelease, NameReleased, OwnedHold, WriteContext, ZONE_KIND};
use utoipa::ToSchema;

use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{not_found, rfc3339};
use crate::state::AppState;
use crate::token_api::{run, write, write_context_with};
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

/// The name of a deleted site that only its last owner can take for now, or of a former address of the app that nobody
/// can.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HeldNameDocument {
    /// The name.
    #[schema(example = "garden")]
    pub name: String,
    /// Where the site was.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// The login name of the account that can take it; absent when that account is deleted, the site was blocked or reported, or there was
    /// no site: then nobody can.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "alice")]
    pub owner: Option<String>,
    /// From when on everybody can take it (RFC 3339, UTC).
    pub held_until: String,
    /// The addresses this app had until a short time ago that hold the name; absent when there is none. To release
    /// such a name takes `former_app=true`: whoever gets it inherits the bookmarks and the saved passwords of the old app.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub former_app: Vec<String>,
}

impl HeldNameDocument {
    pub(crate) fn new(hold: OwnedHold) -> Result<Self, Problem> {
        Ok(Self {
            held_until: rfc3339(hold.held_until)?,
            name: hold.name,
            address: hold.address,
            owner: hold.owner,
            former_app: hold.former_app,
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
    app_host: &str,
    now: i64,
) -> Result<HeldNameList, Problem> {
    let page = db
        .held_names(&known(domain)?, query, app_host, now)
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
/// 404 for an unknown zone and for a name that is not held, 409 for a former address of the app without `former_app` and
/// for the address it has now, 500.
pub(crate) fn release(
    db: &Database,
    key: &HeldNameKey,
    app_host: &str,
    former_app: bool,
    ctx: &WriteContext,
) -> Result<HeldNameReleased, Problem> {
    let (domain, name) = (&key.domain, &key.name);
    let release = NameRelease {
        zone: &known(domain)?,
        name,
        app_host,
        former_app,
    };
    let (kind, detail) = match db
        .release_name(&release, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        NameReleased::Released(released) => {
            return Ok(HeldNameReleased {
                dry_run: ctx.dry_run,
                released: HeldNameDocument::new(released)?,
            });
        }
        NameReleased::NotHeld => (
            ProblemKind::NotFound,
            format!("the name {name:?} is not held in a zone {domain:?}"),
        ),
        NameReleased::FormerApp(hosts) => (
            ProblemKind::FormerAppAddress,
            format!(
                "this app was at {} until a short time ago: whoever gets the name inherits the bookmarks and the saved passwords of the old app, and what browsers stored for it; to release it all the same, confirm that with former_app=true (on the host: --former-app)",
                hosts.join(" and ")
            ),
        ),
        NameReleased::AppAddress(host) => (
            ProblemKind::Conflict,
            format!("this app is at {host}; the address it has is never released"),
        ),
    };
    Err(Problem::with_detail(kind, detail))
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
        (status = 200, description = "A page of the names of deleted sites that are held for their last owner (those that were published at least 24 hours before) or for nobody (those that were blocked or reported), and of former addresses of this app, by name", body = HeldNameList),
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
    let app_host = state.auth().app_origin.host().to_owned();
    let page = run(&state, move |db| {
        list(db, &key.domain, &query, &app_host, now)
    });
    match page.await {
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
    let query = ReleaseQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    let ctx = write_context_with(state, &parts, query.dry_run)?;
    let app_host = state.auth().app_origin.host().to_owned();
    let released = write(state, &parts, move |db| {
        release(db, &key, &app_host, query.former_app, &ctx)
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
        ("former_app" = Option<bool>, Query, description = "Confirms that a former address of this app goes. Whoever gets the name inherits the bookmarks and the saved passwords of the old app, and what browsers stored for it; without this such a name is not released, also not in a dry run"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Everybody can take the name now (or could, after a dry run)", body = HeldNameReleased),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone, or the name is not held there", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The name is a former address of this app and former_app=true is missing (former-app-address), or it is needed for the address the app has now, which is never released (conflict)", body = ProblemBody, content_type = "application/problem+json"),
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
