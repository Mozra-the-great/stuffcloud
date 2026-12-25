//! What all accounts use, for an admin (#50, ADR 0062).
//!
//! - `GET /api/v1/admin/usage`: the accounts of persons and programs with what they use and may use, the most storage first, as
//!   `stuffcloud-app usage list`. An entry is the document of [`crate::account_limits`], so it can be changed and written there.
//! - `GET /api/v1/admin/usage/disk`: the room on the disk with the sites, and how much of it uploads leave alone, as
//!   `stuffcloud-app usage disk`.
//!
//! Both need `admin:users:read` and change nothing.

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::account_usage::UsageQuery;
use stuffcloud_db::Database;
use stuffcloud_storage::Free;
use utoipa::ToSchema;

use crate::account_limits::{AccountLimitsDocument, document};
use crate::hosting::{Hosting, reserve_files};
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::state::AppState;
use crate::token_api::run;

/// The usage of all accounts below `/api/v1`.
pub const USAGE_PATH: &str = "/admin/usage";
/// The room on the disk below `/api/v1`.
pub const DISK_PATH: &str = "/admin/usage/disk";

/// A page of what the accounts use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountUsageList {
    /// The accounts with their limits and what they use (`meta.used`), the most storage first, then by login name.
    pub accounts: Vec<AccountLimitsDocument>,
    /// The value of `after` for the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "4096-alice")]
    pub next: Option<String>,
}

/// The room on the disk with the files of the sites.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct DiskUsage {
    /// Whether this instance hosts sites (`STUFFCLOUD_SITES_DIR`). Without it nothing else is known.
    pub hosting: bool,
    /// The bytes that are free there, whoever fills the disk; absent when nobody can say.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = 80_000_000_000_u64)]
    pub free_bytes: Option<u64>,
    /// The files and directories that there is room for; absent when nobody can say, and on file systems without such a limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = 6_000_000)]
    pub free_files: Option<u64>,
    /// The bytes that uploads leave free (`STUFFCLOUD_SITES_RESERVE_MB`); 0: they fill the disk.
    #[schema(example = 1_000_000_000)]
    pub reserve_bytes: u64,
    /// The files and directories that uploads leave free; it follows from `reserve_bytes`.
    #[schema(example = 61035)]
    pub reserve_files: u64,
    /// Less than that is free: uploads are refused until there is more room. Publishing and deleting still work.
    pub nearly_full: bool,
}

/// A page of the accounts.
///
/// # Errors
///
/// 500.
pub(crate) fn list(
    db: &Database,
    query: &UsageQuery,
    now: i64,
) -> Result<AccountUsageList, Problem> {
    let page = db
        .account_usage(query, now)
        .map_err(|error| Problem::database(&error))?;
    Ok(AccountUsageList {
        accounts: page
            .accounts
            .iter()
            .map(document)
            .collect::<Result<_, _>>()?,
        next: page.next.map(|cursor| cursor.to_string()),
    })
}

/// The room, from what the file system said.
pub(crate) fn disk(hosting: &Hosting, free: Free) -> DiskUsage {
    let reserve_bytes = hosting.reserve_bytes();
    DiskUsage {
        hosting: hosting.is_configured(),
        free_bytes: free.bytes,
        free_files: free.entries,
        reserve_bytes,
        reserve_files: reserve_files(reserve_bytes),
        nearly_full: hosting.is_nearly_full(&free),
    }
}

/// `GET /api/v1/admin/usage`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/usage",
    tag = "admin",
    operation_id = "listAccountUsage",
    params(
        ("limit" = Option<u16>, Query, description = "Accounts on the page, 1 to 200 (default 50)"),
        ("after" = Option<String>, Query, description = "Continue after this account (`next` of the page before)"),
    ),
    responses(
        (status = 200, description = "A page of all accounts, of persons and of programs, sorted by the storage of their sites, the most first. An account whose storage changes between two pages can be on both or on none", body = AccountUsageList),
        (status = 400, description = "Invalid query (an unknown or repeated parameter, a value that is not allowed)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_account_usage(
    State(state): State<AppState>,
    RawQuery(query): RawQuery,
) -> Response {
    let query = match UsageQuery::parse(query.as_deref()) {
        Ok(query) => query,
        Err(error) => {
            return Problem::with_detail(ProblemKind::BadRequest, error.to_string())
                .into_response();
        }
    };
    let now = state.now_millis();
    match run(&state, move |db| list(db, &query, now)).await {
        Ok(page) => Json(page).into_response(),
        Err(problem) => problem.into_response(),
    }
}

/// `GET /api/v1/admin/usage/disk`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/usage/disk",
    tag = "admin",
    operation_id = "getDiskUsage",
    responses(
        (status = 200, description = "The room on the disk with the sites. It is asked for at each request", body = DiskUsage),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:users:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_disk_usage(State(state): State<AppState>) -> Response {
    let hosting = state.hosting();
    Json(disk(hosting, hosting.free().await)).into_response()
}
