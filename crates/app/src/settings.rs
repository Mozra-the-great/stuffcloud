//! Settings groups (SPEC 10.2/10.3): `/api/v1/settings/<group>`.
//!
//! A settings group is a singleton resource. One that was never written does not exist
//! (`GET` answers 404) and its defaults apply; `DELETE` resets it to the defaults.

use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use axum::response::{IntoResponse, Response};
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::legal::Legal;
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::oidc::Oidc;
use stuffcloud_core::provider_only::ProviderOnly;
use stuffcloud_core::required_factor::RequiredFactor;
use stuffcloud_core::settings::{Appearance, Quotas, ReservedNames, Signup, TokenLimits};
use stuffcloud_core::smtp::Smtp;
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::tool_switches::ToolSwitches;

use crate::problem::ProblemBody;
use crate::resource::{self, Envelope, WriteResult};
use crate::state::AppState;

/// Resource kind of the settings groups in the store and the audit log.
pub const KIND: &str = "settings";

/// Route of the `reserved-names` group below `/api/v1`.
pub const RESERVED_NAMES_PATH: &str = "/settings/reserved-names";

/// Route of the `signup` group below `/api/v1`.
pub const SIGNUP_PATH: &str = "/settings/signup";

/// Route of the `second-factor` group below `/api/v1`.
pub const REQUIRED_FACTOR_PATH: &str = "/settings/second-factor";
/// Route of the group that says for how long accounts of the provider alone can be used after a login there, below `/api/v1`.
pub const PROVIDER_ONLY_PATH: &str = "/settings/provider-only";

/// Route of the `smtp` group below `/api/v1`.
pub const SMTP_PATH: &str = "/settings/smtp";

/// Route of the `oidc` group below `/api/v1`.
pub const OIDC_PATH: &str = "/settings/oidc";

/// Route of the `appearance` group below `/api/v1`.
pub const APPEARANCE_PATH: &str = "/settings/appearance";

/// Route of the `tools` group below `/api/v1`.
pub const TOOL_SWITCHES_PATH: &str = "/settings/tools";

/// Route of the `legal` group below `/api/v1`.
pub const LEGAL_PATH: &str = "/settings/legal";

/// Route of the `tokens` group below `/api/v1`.
pub const TOKENS_SETTINGS_PATH: &str = "/settings/tokens";

/// Route of the `lifetimes` group below `/api/v1`.
pub const LIFETIMES_PATH: &str = "/settings/lifetimes";
/// Route of the `texts` group below `/api/v1`.
pub const TEXTS_PATH: &str = "/settings/texts";
/// Route of the `blocklist` group below `/api/v1`.
pub const BLOCKLIST_SETTINGS_PATH: &str = "/settings/blocklist";

/// Route of the `anonymous-sites` group below `/api/v1`.
pub const ANONYMOUS_SITE_SETTINGS_PATH: &str = "/settings/anonymous-sites";

/// Route of the `archives` group below `/api/v1`.
pub const ARCHIVES_PATH: &str = "/settings/archives";
/// Route of the `quotas` group below `/api/v1`.
pub const QUOTAS_PATH: &str = "/settings/quotas";

/// `GET /api/v1/settings/reserved-names`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/reserved-names",
    tag = "settings",
    operation_id = "getReservedNames",
    responses(
        (status = 200, description = "The reserved names", body = Envelope<ReservedNames>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 404, description = "Never written; the defaults (no names) apply", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_reserved_names(State(state): State<AppState>) -> Response {
    resource::get::<ReservedNames>(&state, KIND, ReservedNames::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/reserved-names`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/reserved-names",
    tag = "settings",
    operation_id = "putReservedNames",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = ReservedNames, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<ReservedNames>),
        (status = 201, description = "Created", body = WriteResult<ReservedNames>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_reserved_names(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<ReservedNames>(&state, request, KIND, ReservedNames::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/reserved-names` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/reserved-names",
    tag = "settings",
    operation_id = "deleteReservedNames",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<ReservedNames>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_reserved_names(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<ReservedNames>(&state, &parts, KIND, ReservedNames::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/signup`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/signup",
    tag = "settings",
    operation_id = "getSignup",
    responses(
        (status = 200, description = "The sign-up mode", body = Envelope<Signup>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 404, description = "Never written; the default mode invite-only applies", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_signup(State(state): State<AppState>) -> Response {
    resource::get::<Signup>(&state, KIND, Signup::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/signup`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/signup",
    tag = "settings",
    operation_id = "putSignup",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Signup, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Signup>),
        (status = 201, description = "Created", body = WriteResult<Signup>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0026), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_signup(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Signup>(&state, request, KIND, Signup::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/signup` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/signup",
    tag = "settings",
    operation_id = "deleteSignup",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Signup>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0026), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_signup(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Signup>(&state, &parts, KIND, Signup::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/smtp`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/smtp",
    tag = "settings",
    operation_id = "getSmtp",
    responses(
        (status = 200, description = "Where the instance sends its mail. The password is a reference to the deployment configuration or says only that a value is stored; `meta.secrets.password` has when it was set and whether it can be used", body = Envelope<Smtp>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:read (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written: the instance sends no mail", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_smtp(State(state): State<AppState>) -> Response {
    resource::get::<Smtp>(&state, KIND, Smtp::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/smtp`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/smtp",
    tag = "settings",
    operation_id = "putSmtp",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Smtp, description = "The full writable shape; a `meta` member is ignored. The password is null or an object with exactly one member: `ref` (the name of a STUFFCLOUD_SECRET_ variable of the deployment), `value` (write-only: stored encrypted, never returned) or `stored`: true (keep the stored value; refused with secret-needs-reentry when host, port or security change)"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Smtp>),
        (status = 201, description = "Created", body = WriteResult<Smtp>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0026), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "A value, but the instance has no usable secrets key (secrets-not-configured); or the stored password is kept while host, port or security change (secret-needs-reentry)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_smtp(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Smtp>(&state, request, KIND, Smtp::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/smtp` (the instance sends no mail again).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/smtp",
    tag = "settings",
    operation_id = "deleteSmtp",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Smtp>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0026), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_smtp(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Smtp>(&state, &parts, KIND, Smtp::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/oidc`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/oidc",
    tag = "settings",
    operation_id = "getOidc",
    responses(
        (status = 200, description = "How people log in through the operator's OpenID provider. The client secret is a reference to the deployment configuration or says only that a value is stored; `meta.secrets.client_secret` has when it was set and whether it can be used", body = Envelope<Oidc>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:read (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written: there is no single sign-on", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_oidc(State(state): State<AppState>) -> Response {
    resource::get::<Oidc>(&state, KIND, Oidc::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/oidc`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/oidc",
    tag = "settings",
    operation_id = "putOidc",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Oidc, description = "The full writable shape; a `meta` member is ignored. The client secret is null (a public client) or an object with exactly one member: `ref` (the name of a STUFFCLOUD_SECRET_ variable of the deployment), `value` (write-only: stored encrypted, never returned) or `stored`: true (keep the stored value; refused with secret-needs-reentry when the issuer changes)"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Oidc>),
        (status = 201, description = "Created", body = WriteResult<Oidc>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0026), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "A value, but the instance has no usable secrets key (secrets-not-configured); or the stored client secret is kept while the issuer changes (secret-needs-reentry)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_oidc(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Oidc>(&state, request, KIND, Oidc::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/oidc` (single sign-on is off again; linked accounts stay linked).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/oidc",
    tag = "settings",
    operation_id = "deleteOidc",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Oidc>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0026), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_oidc(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Oidc>(&state, &parts, KIND, Oidc::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/appearance`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/appearance",
    tag = "settings",
    operation_id = "getAppearance",
    responses(
        (status = 200, description = "How the web UI looks for every visitor (the season decoration)", body = Envelope<Appearance>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 404, description = "Never written; the defaults (season auto) apply", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_appearance(State(state): State<AppState>) -> Response {
    resource::get::<Appearance>(&state, KIND, Appearance::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/appearance`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/appearance",
    tag = "settings",
    operation_id = "putAppearance",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Appearance, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Appearance>),
        (status = 201, description = "Created", body = WriteResult<Appearance>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields (an unknown season set among them), all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_appearance(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Appearance>(&state, request, KIND, Appearance::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/appearance` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/appearance",
    tag = "settings",
    operation_id = "deleteAppearance",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Appearance>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_appearance(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Appearance>(&state, &parts, KIND, Appearance::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/tools`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/tools",
    tag = "settings",
    operation_id = "getToolSwitches",
    responses(
        (status = 200, description = "The tools that are switched off for every visitor", body = Envelope<ToolSwitches>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 404, description = "Never written; no tool is switched off", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_tool_switches(State(state): State<AppState>) -> Response {
    resource::get::<ToolSwitches>(&state, KIND, ToolSwitches::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/tools`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/tools",
    tag = "settings",
    operation_id = "putToolSwitches",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = ToolSwitches, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<ToolSwitches>),
        (status = 201, description = "Created", body = WriteResult<ToolSwitches>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields (an unknown tool id among them), all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_tool_switches(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<ToolSwitches>(&state, request, KIND, ToolSwitches::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/tools` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/tools",
    tag = "settings",
    operation_id = "deleteToolSwitches",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<ToolSwitches>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_tool_switches(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<ToolSwitches>(&state, &parts, KIND, ToolSwitches::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/legal`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/legal",
    tag = "settings",
    operation_id = "getLegal",
    responses(
        (status = 200, description = "What the operator says about themselves; an empty field is not given", body = Envelope<Legal>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 404, description = "Never written; no imprint and no additions to the privacy page are given", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_legal(State(state): State<AppState>) -> Response {
    resource::get::<Legal>(&state, KIND, Legal::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/legal`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/legal",
    tag = "settings",
    operation_id = "putLegal",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Legal, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Legal>),
        (status = 201, description = "Created", body = WriteResult<Legal>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields (an unknown tool id among them), all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_legal(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Legal>(&state, request, KIND, Legal::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/legal` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/legal",
    tag = "settings",
    operation_id = "deleteLegal",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Legal>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_legal(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Legal>(&state, &parts, KIND, Legal::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/tokens`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/tokens",
    tag = "settings",
    operation_id = "getTokenSettings",
    responses(
        (status = 200, description = "The limits of API tokens", body = Envelope<TokenLimits>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 404, description = "Never written; the defaults apply (a token with an admin scope lives at most 90 days)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_token_settings(State(state): State<AppState>) -> Response {
    resource::get::<TokenLimits>(&state, KIND, TokenLimits::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/tokens`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/tokens",
    tag = "settings",
    operation_id = "putTokenSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = TokenLimits, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<TokenLimits>),
        (status = 201, description = "Created", body = WriteResult<TokenLimits>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_token_settings(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<TokenLimits>(&state, request, KIND, TokenLimits::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/tokens` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/tokens",
    tag = "settings",
    operation_id = "deleteTokenSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<TokenLimits>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_token_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<TokenLimits>(&state, &parts, KIND, TokenLimits::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/lifetimes`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/lifetimes",
    tag = "settings",
    operation_id = "getLifetimes",
    responses(
        (status = 200, description = "How long sites live", body = Envelope<Lifetimes>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:settings:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written; the defaults apply (30 days, 365 at most, kept for 7 days after the end)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_lifetimes(State(state): State<AppState>) -> Response {
    resource::get::<Lifetimes>(&state, KIND, Lifetimes::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/lifetimes`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/lifetimes",
    tag = "settings",
    operation_id = "putLifetimes",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Lifetimes, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Lifetimes>),
        (status = 201, description = "Created", body = WriteResult<Lifetimes>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_lifetimes(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Lifetimes>(&state, request, KIND, Lifetimes::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/lifetimes` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/lifetimes",
    tag = "settings",
    operation_id = "deleteLifetimes",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Lifetimes>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_lifetimes(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Lifetimes>(&state, &parts, KIND, Lifetimes::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/texts`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/texts",
    tag = "settings",
    operation_id = "getTextSettings",
    responses(
        (status = 200, description = "What a text can be", body = Envelope<TextSettings>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:settings:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written; the defaults apply (50 files, 1000 kilobytes each and 2000 together, pictures allowed)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_text_settings(State(state): State<AppState>) -> Response {
    resource::get::<TextSettings>(&state, KIND, TextSettings::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/texts`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/texts",
    tag = "settings",
    operation_id = "putTextSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = TextSettings, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<TextSettings>),
        (status = 201, description = "Created", body = WriteResult<TextSettings>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_text_settings(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<TextSettings>(&state, request, KIND, TextSettings::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/texts` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/texts",
    tag = "settings",
    operation_id = "deleteTextSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<TextSettings>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_text_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<TextSettings>(&state, &parts, KIND, TextSettings::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/anonymous-sites`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/anonymous-sites",
    tag = "settings",
    operation_id = "getAnonymousSiteSettings",
    responses(
        (status = 200, description = "What sites without an account may have", body = Envelope<AnonymousSites>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:settings:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written; the defaults apply (10 MB, 100 files and 30 days for a site, 100 sites and 1000 MB in all)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_anonymous_site_settings(State(state): State<AppState>) -> Response {
    resource::get::<AnonymousSites>(&state, KIND, AnonymousSites::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/anonymous-sites`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/anonymous-sites",
    tag = "settings",
    operation_id = "putAnonymousSiteSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = AnonymousSites, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<AnonymousSites>),
        (status = 201, description = "Created", body = WriteResult<AnonymousSites>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_anonymous_site_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    resource::put::<AnonymousSites>(&state, request, KIND, AnonymousSites::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/anonymous-sites` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/anonymous-sites",
    tag = "settings",
    operation_id = "deleteAnonymousSiteSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<AnonymousSites>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_anonymous_site_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<AnonymousSites>(&state, &parts, KIND, AnonymousSites::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/archives`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/archives",
    tag = "settings",
    operation_id = "getArchiveSettings",
    responses(
        (status = 200, description = "What archives that become sites may take", body = Envelope<ArchiveSettings>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:settings:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written; the defaults apply (100 times the size, 8 archives at once and 1 of an account)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_archive_settings(State(state): State<AppState>) -> Response {
    resource::get::<ArchiveSettings>(&state, KIND, ArchiveSettings::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/archives`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/archives",
    tag = "settings",
    operation_id = "putArchiveSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = ArchiveSettings, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<ArchiveSettings>),
        (status = 201, description = "Created", body = WriteResult<ArchiveSettings>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_archive_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    resource::put::<ArchiveSettings>(&state, request, KIND, ArchiveSettings::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/archives` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/archives",
    tag = "settings",
    operation_id = "deleteArchiveSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<ArchiveSettings>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_archive_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<ArchiveSettings>(&state, &parts, KIND, ArchiveSettings::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/quotas`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/quotas",
    tag = "settings",
    operation_id = "getQuotas",
    responses(
        (status = 200, description = "The quotas of accounts", body = Envelope<Quotas>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:settings:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written; the defaults apply (100 sites per account)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_quotas(State(state): State<AppState>) -> Response {
    resource::get::<Quotas>(&state, KIND, Quotas::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/quotas`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/quotas",
    tag = "settings",
    operation_id = "putQuotas",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = Quotas, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<Quotas>),
        (status = 201, description = "Created", body = WriteResult<Quotas>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_quotas(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<Quotas>(&state, request, KIND, Quotas::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/quotas` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/quotas",
    tag = "settings",
    operation_id = "deleteQuotas",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<Quotas>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_quotas(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<Quotas>(&state, &parts, KIND, Quotas::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/second-factor`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/second-factor",
    tag = "settings",
    operation_id = "getRequiredFactor",
    responses(
        (status = 200, description = "Whose accounts need a second factor", body = Envelope<RequiredFactor>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:read (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written: nobody has to have one", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_required_factor(State(state): State<AppState>) -> Response {
    resource::get::<RequiredFactor>(&state, KIND, RequiredFactor::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/second-factor`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/second-factor",
    tag = "settings",
    operation_id = "putRequiredFactor",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff and how many accounts have to set one up, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = RequiredFactor, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<RequiredFactor>),
        (status = 201, description = "Created", body = WriteResult<RequiredFactor>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0077), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "It would ask a second factor of the own account, which has none (own-second-factor-missing); also for a dry run", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_required_factor(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    resource::put::<RequiredFactor>(&state, request, KIND, RequiredFactor::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/second-factor` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/second-factor",
    tag = "settings",
    operation_id = "deleteRequiredFactor",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<RequiredFactor>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0077), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_required_factor(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<RequiredFactor>(&state, &parts, KIND, RequiredFactor::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/provider-only`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/provider-only",
    tag = "settings",
    operation_id = "getProviderOnly",
    responses(
        (status = 200, description = "For how long an account that logs in through the provider only can be used after a login there, and whether new accounts are such ones", body = Envelope<ProviderOnly>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:read (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written: the defaults apply (7 days, new accounts are not restricted)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_provider_only(State(state): State<AppState>) -> Response {
    resource::get::<ProviderOnly>(&state, KIND, ProviderOnly::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/provider-only`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/provider-only",
    tag = "settings",
    operation_id = "putProviderOnly",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = ProviderOnly, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<ProviderOnly>),
        (status = 201, description = "Created", body = WriteResult<ProviderOnly>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0081), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_provider_only(State(state): State<AppState>, request: Request<Body>) -> Response {
    resource::put::<ProviderOnly>(&state, request, KIND, ProviderOnly::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/provider-only` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/provider-only",
    tag = "settings",
    operation_id = "deleteProviderOnly",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<ProviderOnly>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account lacks the permission admin:settings:write, the request is an API token's (only a browser session may change this group, ADR 0081), or the session has not confirmed its password or a passkey recently (step-up-required) (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_provider_only(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<ProviderOnly>(&state, &parts, KIND, ProviderOnly::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/settings/blocklist`.
#[utoipa::path(
    get,
    path = "/api/v1/settings/blocklist",
    tag = "settings",
    operation_id = "getBlocklistSettings",
    responses(
        (status = 200, description = "How many entries the blocklist can have", body = Envelope<BlocklistLimits>,
            headers(("ETag" = String, description = "Strong entity tag, for If-Match"))),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:settings:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written; the defaults apply (10 MB, 100 files and 30 days for a site, 100 sites and 1000 MB in all)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_blocklist_settings(State(state): State<AppState>) -> Response {
    resource::get::<BlocklistLimits>(&state, KIND, BlocklistLimits::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `PUT /api/v1/settings/blocklist`.
#[utoipa::path(
    put,
    path = "/api/v1/settings/blocklist",
    tag = "settings",
    operation_id = "putBlocklistSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("managed" = Option<bool>, Query, description = "Set (true) or clear (false) the mark \"managed as code\" (meta.managed); without it the mark stays as it is"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
    ),
    request_body(content = BlocklistLimits, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = WriteResult<BlocklistLimits>),
        (status = 201, description = "Created", body = WriteResult<BlocklistLimits>),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields, all of them listed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_blocklist_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    resource::put::<BlocklistLimits>(&state, request, KIND, BlocklistLimits::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `DELETE /api/v1/settings/blocklist` (reset to the defaults).
#[utoipa::path(
    delete,
    path = "/api/v1/settings/blocklist",
    tag = "settings",
    operation_id = "deleteBlocklistSettings",
    params(
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
    ),
    responses(
        (status = 200, description = "Deleted (or a dry run)", body = WriteResult<BlocklistLimits>),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "Authenticated, but the account or token lacks the permission admin:settings:write (docs/api/permissions.md)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "Never written", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_blocklist_settings(
    State(state): State<AppState>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    resource::delete::<BlocklistLimits>(&state, &parts, KIND, BlocklistLimits::GROUP)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
