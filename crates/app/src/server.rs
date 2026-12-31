//! The router and the signal to stop. The HTTP server is in [`crate::connections`].

use axum::Router;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use stuffcloud_core::policy::Requirement;
use stuffcloud_core::scope::{Area, Level, Permission};
use tower_http::catch_panic::CatchPanicLayer;

use crate::access::{Declared, Endpoints};
use crate::account_data::{EXPORT_PATH, export_account};
use crate::account_deletion::{delete_account, delete_user};
use crate::account_limits::{
    OWN_LIMITS_PATH, USER_LIMITS_PATH, get_own_limits, get_user_limits, put_user_limits,
};
use crate::account_sign_in::{USER_SIGN_IN_PATH, get_user_sign_in, put_user_sign_in};
use crate::account_usage::{DISK_PATH, USAGE_PATH, get_disk_usage, list_account_usage};
use crate::accounts::{
    ACCOUNT_PATH, LOGIN_PATH, PASSWORD_PATH, REGISTER_PATH, RESET_PATH, change_password,
    get_account, login, register, reset_password,
};
use crate::admin_accounts::{
    USER_FACTOR_RELEASE_PATH, USER_PATH, USERS_PATH, get_user, list_users, put_user,
    release_user_factor,
};
use crate::anonymous_sites::{
    ANONYMOUS_FILE_PATH, ANONYMOUS_FILES_PATH, ANONYMOUS_HOSTING_PATH, ANONYMOUS_LIFETIME_PATH,
    ANONYMOUS_PUBLISH_PATH, ANONYMOUS_PUT_UP_PATH, ANONYMOUS_SITE_PATH, ANONYMOUS_SITES_PATH,
    ANONYMOUS_TAKE_DOWN_PATH, ANONYMOUS_VERSION_PATH, ANONYMOUS_VERSIONS_PATH,
    create_anonymous_site, delete_anonymous_site, delete_anonymous_site_file,
    drop_anonymous_site_version, get_anonymous_hosting, get_anonymous_site,
    list_anonymous_version_files, publish_anonymous_site_version, put_anonymous_site_file,
    put_anonymous_site_up, set_anonymous_site_lifetime, start_anonymous_site_version,
    take_anonymous_site_down,
};
use crate::audit_api::{AUDIT_PATH, list_audit_log};
use crate::blocklist::{
    BLOCKLIST_ENTRY_PATH, BLOCKLIST_PATH, BLOCKLIST_SITE_PATH, allow_site_content,
    delete_blocklist_entry, get_blocklist_entry, list_blocklist, put_blocklist_entry,
};
use crate::edit_links::{EDIT_LINK_PATH, remove_edit_link, set_edit_link};
use crate::held_names::{HELD_NAME_PATH, HELD_NAMES_PATH, list_held_names, release_held_name};
use crate::invitations::{
    INVITATION_PATH, INVITATIONS_PATH, RESET_LINK_PATH, create_invitation, create_reset_link,
    list_invitations, revoke_invitation,
};
use crate::mail_api::{FEATURES_PATH, RESET_REQUEST_PATH, get_features, request_password_reset};
use crate::middleware::{
    observe, panic_response, problems_for_bare_errors, security_headers, timeout,
};
use crate::oidc_api::{
    IDENTITIES_PATH, IDENTITY_OPTIONS_PATH, IDENTITY_PATH, OIDC_ACCOUNT_PATH,
    OIDC_LOGIN_OPTIONS_PATH, OIDC_LOGIN_PATH, OIDC_STEP_UP_OPTIONS_PATH, OIDC_STEP_UP_PATH,
    begin_identity_link, begin_oidc_login, begin_oidc_step_up, create_oidc_account, link_identity,
    list_identities, login_oidc, step_up_oidc, unlink_identity,
};
use crate::passkey_api::{
    PASSKEY_LOGIN_OPTIONS_PATH, PASSKEY_LOGIN_PATH, PASSKEY_OPTIONS_PATH, PASSKEY_PATH,
    PASSKEY_STEP_UP_OPTIONS_PATH, PASSKEY_STEP_UP_PATH, PASSKEYS_PATH, add_passkey,
    begin_passkey_login, begin_passkey_registration, begin_passkey_step_up, delete_passkey,
    get_passkey, list_passkeys, login_passkey, put_passkey, step_up_passkey,
};
use crate::problem::{Problem, ProblemKind};
use crate::reports::{
    BAN_OWNER_PATH, HANDLE_REPORT_PATH, REPORT_PATH, REPORTS_PATH, ban_reported_owner, get_report,
    handle_report, list_reports,
};
use crate::request_body::{
    LEGAL, MODERATION, NAMES, NEW_PASSKEY, PASSKEY_ANSWER, PROVIDER, PROVIDER_ANSWER, SMALL, Takes,
    ZONE,
};
use crate::second_factor::{
    LOGIN_SECOND_FACTOR_PATH, RECOVERY_CODES_PATH, SECOND_FACTOR_PATH, STEP_UP_PATH,
    TOTP_CONFIRM_PATH, TOTP_PATH, begin_totp, confirm_totp, disable_totp, get_second_factor,
    login_second_factor, regenerate_recovery_codes, step_up,
};
use crate::secrets_api::{REWRAP_PATH, SECRETS_PATH, get_secrets_status, rewrap_secrets};
use crate::session_list::{
    OWN_SESSION_PATH, OWN_SESSIONS_PATH, USER_SESSIONS_PATH, end_one_session, end_user_sessions,
    list_sessions,
};
use crate::sessions::{SESSION_PATH, SESSIONS_PATH, delete_session, delete_sessions, get_session};
use crate::settings::{
    ANONYMOUS_SITE_SETTINGS_PATH, APPEARANCE_PATH, ARCHIVES_PATH, BLOCKLIST_SETTINGS_PATH,
    LEGAL_PATH, LIFETIMES_PATH, OIDC_PATH, PROVIDER_ONLY_PATH, QUOTAS_PATH, REQUIRED_FACTOR_PATH,
    RESERVED_NAMES_PATH, SIGNUP_PATH, SMTP_PATH, TEXTS_PATH, TOKENS_SETTINGS_PATH,
    TOOL_SWITCHES_PATH, delete_anonymous_site_settings, delete_appearance, delete_archive_settings,
    delete_blocklist_settings, delete_legal, delete_lifetimes, delete_oidc, delete_provider_only,
    delete_quotas, delete_required_factor, delete_reserved_names, delete_signup, delete_smtp,
    delete_text_settings, delete_token_settings, delete_tool_switches, get_anonymous_site_settings,
    get_appearance, get_archive_settings, get_blocklist_settings, get_legal, get_lifetimes,
    get_oidc, get_provider_only, get_quotas, get_required_factor, get_reserved_names, get_signup,
    get_smtp, get_text_settings, get_token_settings, get_tool_switches,
    put_anonymous_site_settings, put_appearance, put_archive_settings, put_blocklist_settings,
    put_legal, put_lifetimes, put_oidc, put_provider_only, put_quotas, put_required_factor,
    put_reserved_names, put_signup, put_smtp, put_text_settings, put_token_settings,
    put_tool_switches,
};
use crate::sign_in_changes::{SIGN_IN_CHANGES_PATH, list_sign_in_changes};
use crate::site_archive::{ARCHIVE_PATH, start_site_version_from_archive};
use crate::site_blocks::{
    SITE_BLOCK_PATH, SITE_BLOCKS_PATH, end_site_block, get_site_block, list_site_blocks,
    put_site_block,
};
use crate::site_conversions::{TO_FILES_PATH, text_to_files};
use crate::site_files::{
    PUBLISH_PATH, SITE_FILES_PATH, VERSION_FILE_PATH, VERSION_FILES_PATH, VERSION_PATH,
    VERSIONS_PATH, delete_site_file, drop_site_version, list_site_files, list_version_files,
    publish_site_version, put_site_file, start_site_version,
};
use crate::site_passwords::{
    PASS_KEYS_REPLACE_PATH, SITE_PASSWORD_PATH, remove_site_password, replace_pass_keys,
    set_site_password,
};
use crate::site_texts::{
    LINKED_TEXT_PATH, SITE_TEXT_PATH, get_linked_text, get_site_text, put_linked_text,
    put_site_text,
};
use crate::sites::{
    ADMIN_SITE_PATH, ADMIN_SITE_TAKE_DOWN_PATH, ADMIN_SITES_PATH, HOSTING_PATH, SITE_APPEAL_PATH,
    SITE_LIFETIME_PATH, SITE_PATH, SITE_PUT_UP_PATH, SITE_TAKE_DOWN_PATH, SITES_PATH,
    appeal_site_block, create_site, delete_any_site, delete_site, get_any_site, get_hosting,
    get_site, list_all_sites, list_sites, put_site, put_site_up, set_site_lifetime,
    take_any_site_down, take_site_down,
};
use crate::state::AppState;
use crate::text_reads::{
    CONFIRM_UNREAD_PATH, PRESUME_READ_PATH, confirm_texts_unread, presume_texts_read,
};
use crate::token_api::{
    ADMIN_TOKENS_PATH, SERVICE_ACCOUNT_PATH, SERVICE_ACCOUNTS_PATH, TOKEN_PATH, TOKEN_ROTATE_PATH,
    TOKENS_PATH, USER_TOKEN_PATH, USER_TOKEN_ROTATE_PATH, USER_TOKENS_PATH, delete_service_account,
    get_own_token, get_service_account, get_user_token, list_all_tokens, list_own_tokens,
    list_service_accounts, list_user_tokens, put_own_token, put_service_account, put_user_token,
    revoke_all_own_tokens, revoke_all_user_tokens, revoke_own_token, revoke_user_token,
    rotate_own_token, rotate_user_token,
};
use crate::zones::{ZONE_PATH, ZONES_PATH, delete_zone, get_zone, list_zones, put_zone};
use crate::{auth, health, metrics, openapi};

/// Answer for every path that is not a route.
async fn not_found() -> Response {
    Problem::with_detail(ProblemKind::NotFound, "no such route").into_response()
}

/// The prefix of the versioned API.
pub const API_V1: &str = "/api/v1";

/// The path of an `/api/v1` route.
fn v1(path: &str) -> String {
    format!("{API_V1}{path}")
}

/// Every route of the application with the requirement it declares (A-07) and what it takes as its body
/// ([`Takes`], #532). This, with the tables it calls, is the only place that registers routes: a route cannot be added without saying who may use it and how much it reads, and
/// `access::verify` (run at startup) fails the start when the OpenAPI document and this table differ. The
/// table is rendered to `docs/api/permissions.md` (`stuffcloud-app permissions`).
///
/// Reads of the settings groups the client needs before it logs in are `public` (the API is
/// LAN-only and these hold no secret, ADR 0010 decision 4); every write needs the permission
/// of its area. A settings group that may hold anything private (the `smtp` group: the server,
/// the login and where the password comes from) declares `admin:settings:read` for its `GET`.
///
/// Logging in, registering, redeeming a reset link and asking for one by e-mail are `public`
/// (they are how a client gets an account or a session); they still pass the `Origin` and CSRF
/// checks of every write. `GET /features` is `public`: it tells a client whether to offer
/// "forgot your password?" and holds nothing about accounts.
///
/// API tokens (A-08): a route that makes a secret (creating, changing or rotating a token)
/// declares `Requirement::Issue`: a browser session needs a fresh step-up (ADR 0020), a token
/// the scope (and it grants only what it has itself, `crate::tokens`). Reading and revoking need
/// only the permission. The `tokens` settings group is public to read (a client offers an
/// expiry from it). Service accounts are administered with `admin:users:*`; creating one or changing its role is
/// `Requirement::Issue` too (ADR 0046), because a higher role wakes the tokens the lower one kept asleep.
///
/// A password reset link for an account is `Requirement::StepUp(admin:users:write)` (#299): it
/// turns whoever holds it into a lasting interactive session of a person, so only a browser
/// session that confirmed its password or a passkey a moment ago may ask, never a time-limited API token.
///
/// So is every change of a person's role or state (ADR 0033): whoever makes an admin makes a lasting
/// one, so an API token with `admin:users:write` would otherwise be a way round the rule above.
///
/// For the same reason every write of the settings groups `smtp` and `signup` is
/// `Requirement::StepUp(admin:settings:write)` (#320, ADR 0026), and so is one of `oidc` ([`oidc_table`]): the `smtp` group decides where
/// the reset mail goes (a server of one's own receives every reset link), the `signup` group
/// whether anyone may register a lasting account. Every write of `second-factor` needs the step-up too
/// ([`factor_table`], ADR 0077), and every one of `provider-only` (ADR 0081): a token could otherwise take away the rule that it is subject to itself. The other
/// settings groups turn nobody into a session or an account and stay `admin:settings:write`.
///
/// An account that needs a second factor and has none passes the public routes and those marked
/// `while_setting_up` (ADR 0077): what it takes to set one up, to log out and to delete the account. A route
/// without the mark is closed to it, so a new one is closed until somebody decides otherwise. When its time for that is over
/// only those marked `while_locked` are left (ADR 0080): it can log out.
///
/// Setting, replacing and clearing a write-only secret (#152) is a write of its group and has the
/// requirement of that group. Encrypting the stored secrets again under a new key
/// (`POST /admin/secrets/rewrap`) is `admin:settings:write` as ADR 0010 says: it shows no secret,
/// changes no value and sends nothing anywhere, so a token can be used to schedule it. The state of
/// the secrets (counts per key id, never a value) needs `admin:settings:read`.
fn table(endpoints: Endpoints) -> Endpoints {
    let endpoints = endpoints
        .get("/healthz", Requirement::Public, health::live)
        .get("/readyz", Requirement::Public, health::ready)
        .get("/metrics", Requirement::Public, metrics::render)
        .get(
            &v1("/openapi.json"),
            Requirement::Public,
            openapi::openapi_json,
        );
    let endpoints = bounds_table(settings_table(users_table(second_factor_table(own_table(
        endpoints,
    )))));
    factor_table(limits_table(moderation_table(token_table(oidc_table(
        passkey_table(endpoints),
    )))))
}

/// The routes of the login and of the own account.
fn own_table(endpoints: Endpoints) -> Endpoints {
    let read_account = Requirement::Permit(Permission::new(Area::Account, Level::Read));
    // A change of how the account is protected needs the password again (A-05, ADR 0020).
    let step_up_account = Requirement::StepUp(Permission::new(Area::Account, Level::Write));
    endpoints
        .get(&v1(SESSION_PATH), Requirement::Public, get_session)
        .revoke(
            &v1(SESSION_PATH),
            Requirement::Session.while_locked(),
            delete_session,
        )
        .revoke(
            &v1(SESSIONS_PATH),
            Requirement::Session.while_locked(),
            delete_sessions,
        )
        .get(&v1(OWN_SESSIONS_PATH), Requirement::Session, list_sessions)
        // With a confirmed session only: a thief must not end the owner's new ones one by one (ADR 0075).
        .revoke(&v1(OWN_SESSION_PATH), step_up_account, end_one_session)
        .post(
            &v1(LOGIN_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            login,
        )
        .post(
            &v1(REGISTER_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            register,
        )
        .post(
            &v1(RESET_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            reset_password,
        )
        .post(
            &v1(RESET_REQUEST_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            request_password_reset,
        )
        .get(&v1(FEATURES_PATH), Requirement::Public, get_features)
        .get(
            &v1(ACCOUNT_PATH),
            read_account.while_setting_up(),
            get_account,
        )
        // Neither can be undone, so both ask for a confirmed session (A-11, ADR 0045).
        .delete(
            &v1(ACCOUNT_PATH),
            step_up_account.while_setting_up(),
            delete_account,
        )
        .post(
            &v1(EXPORT_PATH),
            step_up_account,
            Takes::Nothing,
            export_account,
        )
        .post(
            &v1(PASSWORD_PATH),
            step_up_account,
            Takes::Json(SMALL),
            change_password,
        )
        .get(
            &v1(SIGN_IN_CHANGES_PATH),
            read_account,
            list_sign_in_changes,
        )
}

/// The routes of the authenticator app, of the recovery codes and of the confirmation of a session.
fn second_factor_table(endpoints: Endpoints) -> Endpoints {
    let read_account = Requirement::Permit(Permission::new(Area::Account, Level::Read));
    let step_up_account = Requirement::StepUp(Permission::new(Area::Account, Level::Write));
    endpoints
        .get(
            &v1(SECOND_FACTOR_PATH),
            read_account.while_setting_up(),
            get_second_factor,
        )
        .post(
            &v1(TOTP_PATH),
            step_up_account.while_setting_up(),
            Takes::Nothing,
            begin_totp,
        )
        .post(
            &v1(TOTP_CONFIRM_PATH),
            Requirement::Session.while_setting_up(),
            Takes::Json(SMALL),
            confirm_totp,
        )
        .delete(&v1(TOTP_PATH), step_up_account, disable_totp)
        .post(
            &v1(RECOVERY_CODES_PATH),
            step_up_account,
            Takes::Nothing,
            regenerate_recovery_codes,
        )
        .post(
            &v1(LOGIN_SECOND_FACTOR_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            login_second_factor,
        )
        .post(
            &v1(STEP_UP_PATH),
            Requirement::Session.while_setting_up(),
            Takes::Json(SMALL),
            step_up,
        )
}

/// The routes with which an admin manages people, and the audit log.
fn users_table(endpoints: Endpoints) -> Endpoints {
    let read_users = Requirement::Permit(Permission::new(Area::AdminUsers, Level::Read));
    let write_users = Requirement::Permit(Permission::new(Area::AdminUsers, Level::Write));
    let step_up_users = Requirement::StepUp(Permission::new(Area::AdminUsers, Level::Write));
    let read_audit = Requirement::Permit(Permission::new(Area::AdminAudit, Level::Read));
    endpoints
        .post(
            &v1(INVITATIONS_PATH),
            write_users,
            Takes::Json(SMALL),
            create_invitation,
        )
        .get(&v1(INVITATIONS_PATH), read_users, list_invitations)
        .delete(&v1(INVITATION_PATH), write_users, revoke_invitation)
        .post(
            &v1(RESET_LINK_PATH),
            step_up_users,
            Takes::Nothing,
            create_reset_link,
        )
        .get(&v1(AUDIT_PATH), read_audit, list_audit_log)
        .get(&v1(USERS_PATH), read_users, list_users)
        .get(&v1(USER_PATH), read_users, get_user)
        .put(&v1(USER_PATH), step_up_users, Takes::Json(SMALL), put_user)
        .delete(&v1(USER_PATH), step_up_users, delete_user)
        .revoke(&v1(USER_SESSIONS_PATH), step_up_users, end_user_sessions)
        // Like the role and the state: it opens an account again that a password alone opens (ADR 0080).
        .post(
            &v1(USER_FACTOR_RELEASE_PATH),
            step_up_users,
            Takes::Nothing,
            release_user_factor,
        )
        // Like the role and the state: lifting the restriction opens ways into the account again (ADR 0081).
        .get(&v1(USER_SIGN_IN_PATH), read_users, get_user_sign_in)
        .put(
            &v1(USER_SIGN_IN_PATH),
            step_up_users,
            Takes::Json(SMALL),
            put_user_sign_in,
        )
}

/// The routes of the settings groups, but for those of [`oidc_table`] and [`bounds_table`], and of the stored secrets.
fn settings_table(endpoints: Endpoints) -> Endpoints {
    let read_settings = Requirement::Permit(Permission::new(Area::AdminSettings, Level::Read));
    let write_settings = Requirement::Permit(Permission::new(Area::AdminSettings, Level::Write));
    let step_up_settings = Requirement::StepUp(Permission::new(Area::AdminSettings, Level::Write));
    endpoints
        .get(
            &v1(RESERVED_NAMES_PATH),
            Requirement::Public,
            get_reserved_names,
        )
        .put(
            &v1(RESERVED_NAMES_PATH),
            write_settings,
            Takes::Json(NAMES),
            put_reserved_names,
        )
        .delete(
            &v1(RESERVED_NAMES_PATH),
            write_settings,
            delete_reserved_names,
        )
        .get(&v1(SIGNUP_PATH), Requirement::Public, get_signup)
        .put(
            &v1(SIGNUP_PATH),
            step_up_settings,
            Takes::Json(SMALL),
            put_signup,
        )
        .delete(&v1(SIGNUP_PATH), step_up_settings, delete_signup)
        .get(&v1(SMTP_PATH), read_settings, get_smtp)
        .put(
            &v1(SMTP_PATH),
            step_up_settings,
            Takes::Json(SMALL),
            put_smtp,
        )
        .delete(&v1(SMTP_PATH), step_up_settings, delete_smtp)
        .get(&v1(SECRETS_PATH), read_settings, get_secrets_status)
        .post(
            &v1(REWRAP_PATH),
            write_settings,
            Takes::Nothing,
            rewrap_secrets,
        )
        .get(&v1(APPEARANCE_PATH), Requirement::Public, get_appearance)
        .put(
            &v1(APPEARANCE_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_appearance,
        )
        .delete(&v1(APPEARANCE_PATH), write_settings, delete_appearance)
        .get(&v1(LEGAL_PATH), Requirement::Public, get_legal)
        .put(
            &v1(LEGAL_PATH),
            write_settings,
            Takes::Json(LEGAL),
            put_legal,
        )
        .delete(&v1(LEGAL_PATH), write_settings, delete_legal)
        .get(
            &v1(TOOL_SWITCHES_PATH),
            Requirement::Public,
            get_tool_switches,
        )
        .put(
            &v1(TOOL_SWITCHES_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_tool_switches,
        )
        .delete(
            &v1(TOOL_SWITCHES_PATH),
            write_settings,
            delete_tool_switches,
        )
}

/// The routes of the settings groups that say how long and how much: tokens, sites and what is in them.
fn bounds_table(endpoints: Endpoints) -> Endpoints {
    let read_settings = Requirement::Permit(Permission::new(Area::AdminSettings, Level::Read));
    let write_settings = Requirement::Permit(Permission::new(Area::AdminSettings, Level::Write));
    endpoints
        .get(
            &v1(TOKENS_SETTINGS_PATH),
            Requirement::Public,
            get_token_settings,
        )
        .put(
            &v1(TOKENS_SETTINGS_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_token_settings,
        )
        .delete(
            &v1(TOKENS_SETTINGS_PATH),
            write_settings,
            delete_token_settings,
        )
        .get(&v1(LIFETIMES_PATH), read_settings, get_lifetimes)
        .put(
            &v1(LIFETIMES_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_lifetimes,
        )
        .delete(&v1(LIFETIMES_PATH), write_settings, delete_lifetimes)
        .get(&v1(TEXTS_PATH), read_settings, get_text_settings)
        .put(
            &v1(TEXTS_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_text_settings,
        )
        .delete(&v1(TEXTS_PATH), write_settings, delete_text_settings)
        .get(
            &v1(ANONYMOUS_SITE_SETTINGS_PATH),
            read_settings,
            get_anonymous_site_settings,
        )
        .put(
            &v1(ANONYMOUS_SITE_SETTINGS_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_anonymous_site_settings,
        )
        .delete(
            &v1(ANONYMOUS_SITE_SETTINGS_PATH),
            write_settings,
            delete_anonymous_site_settings,
        )
        .get(
            &v1(BLOCKLIST_SETTINGS_PATH),
            read_settings,
            get_blocklist_settings,
        )
        .put(
            &v1(BLOCKLIST_SETTINGS_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_blocklist_settings,
        )
        .delete(
            &v1(BLOCKLIST_SETTINGS_PATH),
            write_settings,
            delete_blocklist_settings,
        )
        .get(&v1(ARCHIVES_PATH), read_settings, get_archive_settings)
        .put(
            &v1(ARCHIVES_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_archive_settings,
        )
        .delete(&v1(ARCHIVES_PATH), write_settings, delete_archive_settings)
        .get(&v1(QUOTAS_PATH), read_settings, get_quotas)
        .put(
            &v1(QUOTAS_PATH),
            write_settings,
            Takes::Json(SMALL),
            put_quotas,
        )
        .delete(&v1(QUOTAS_PATH), write_settings, delete_quotas)
}

/// The settings groups that say who needs a second factor (ADR 0077) and for how long a login through the provider counts. Every write needs a step-up like one of `signup`:
/// a token could otherwise take the rule away that it is subject to itself.
fn factor_table(endpoints: Endpoints) -> Endpoints {
    let read_settings = Requirement::Permit(Permission::new(Area::AdminSettings, Level::Read));
    let step_up_settings = Requirement::StepUp(Permission::new(Area::AdminSettings, Level::Write));
    endpoints
        .get(
            &v1(REQUIRED_FACTOR_PATH),
            read_settings,
            get_required_factor,
        )
        .put(
            &v1(REQUIRED_FACTOR_PATH),
            step_up_settings,
            Takes::Json(SMALL),
            put_required_factor,
        )
        .delete(
            &v1(REQUIRED_FACTOR_PATH),
            step_up_settings,
            delete_required_factor,
        )
        // The same for the time after which an account of the provider alone has to log in there again (ADR 0081).
        .get(&v1(PROVIDER_ONLY_PATH), read_settings, get_provider_only)
        .put(
            &v1(PROVIDER_ONLY_PATH),
            step_up_settings,
            Takes::Json(SMALL),
            put_provider_only,
        )
        .delete(
            &v1(PROVIDER_ONLY_PATH),
            step_up_settings,
            delete_provider_only,
        )
}

/// What the edit link of a text opens (ADR 0069), for whoever has it.
fn edit_link_table(endpoints: Endpoints) -> Endpoints {
    endpoints
        .get(
            &v1(LINKED_TEXT_PATH),
            Requirement::EditLink,
            get_linked_text,
        )
        .put(
            &v1(LINKED_TEXT_PATH),
            Requirement::EditLink,
            Takes::Pieces,
            put_linked_text,
        )
}

/// Sites without an account (#54, ADR 0083). The matrix lets everyone have `sites:write` for the first two; whatever the rest does needs the key
/// of the one site it is done to. What such a site cannot have (a chosen name, a public address, a text, a password) has no route here.
fn anonymous_site_table(endpoints: Endpoints) -> Endpoints {
    let everybody = Requirement::Permit(Permission::new(Area::Sites, Level::Write));
    let key = Requirement::SiteKey;
    endpoints
        .get(
            &v1(ANONYMOUS_HOSTING_PATH),
            everybody,
            get_anonymous_hosting,
        )
        .post(
            &v1(ANONYMOUS_SITES_PATH),
            everybody,
            Takes::Json(SMALL),
            create_anonymous_site,
        )
        .get(&v1(ANONYMOUS_SITE_PATH), key, get_anonymous_site)
        .delete(&v1(ANONYMOUS_SITE_PATH), key, delete_anonymous_site)
        .put(
            &v1(ANONYMOUS_LIFETIME_PATH),
            key,
            Takes::Json(SMALL),
            set_anonymous_site_lifetime,
        )
        .post(
            &v1(ANONYMOUS_TAKE_DOWN_PATH),
            key,
            Takes::Nothing,
            take_anonymous_site_down,
        )
        .post(
            &v1(ANONYMOUS_PUT_UP_PATH),
            key,
            Takes::Nothing,
            put_anonymous_site_up,
        )
        .post(
            &v1(ANONYMOUS_VERSIONS_PATH),
            key,
            Takes::Nothing,
            start_anonymous_site_version,
        )
        .delete(
            &v1(ANONYMOUS_VERSION_PATH),
            key,
            drop_anonymous_site_version,
        )
        .post(
            &v1(ANONYMOUS_PUBLISH_PATH),
            key,
            Takes::Json(SMALL),
            publish_anonymous_site_version,
        )
        .get(&v1(ANONYMOUS_FILES_PATH), key, list_anonymous_version_files)
        .put(
            &v1(ANONYMOUS_FILE_PATH),
            key,
            Takes::Pieces,
            put_anonymous_site_file,
        )
        .delete(&v1(ANONYMOUS_FILE_PATH), key, delete_anonymous_site_file)
}

/// The routes of hosted sites (H-05, ADR 0057). The matrix lets everyone have `sites:write`, for the sites without an account
/// ([`anonymous_site_table`]); these routes work on what an account owns, so they need one. A zone decides further who may host in it. What an admin
/// does with everybody's sites goes with the zones; the moderators get theirs with #55.
fn site_table(endpoints: Endpoints) -> Endpoints {
    let read = Requirement::Permit(Permission::new(Area::Sites, Level::Read));
    let own = Requirement::Account(Permission::new(Area::Sites, Level::Write));
    let read_all = Requirement::Permit(Permission::new(Area::AdminZones, Level::Read));
    let write_all = Requirement::Permit(Permission::new(Area::AdminZones, Level::Write));
    endpoints
        .get(&v1(HOSTING_PATH), read, get_hosting)
        .get(&v1(SITES_PATH), read, list_sites)
        .post(&v1(SITES_PATH), own, Takes::Json(SMALL), create_site)
        .get(&v1(SITE_PATH), read, get_site)
        .put(&v1(SITE_PATH), own, Takes::Json(SMALL), put_site)
        .delete(&v1(SITE_PATH), own, delete_site)
        .put(
            &v1(SITE_LIFETIME_PATH),
            own,
            Takes::Json(SMALL),
            set_site_lifetime,
        )
        .put(
            &v1(SITE_PASSWORD_PATH),
            own,
            Takes::Json(SMALL),
            set_site_password,
        )
        .delete(&v1(SITE_PASSWORD_PATH), own, remove_site_password)
        .post(
            &v1(SITE_APPEAL_PATH),
            own,
            Takes::Json(SMALL),
            appeal_site_block,
        )
        .post(
            &v1(SITE_TAKE_DOWN_PATH),
            own,
            Takes::Nothing,
            take_site_down,
        )
        .post(&v1(SITE_PUT_UP_PATH), own, Takes::Nothing, put_site_up)
        .get(&v1(SITE_TEXT_PATH), read, get_site_text)
        .put(&v1(SITE_TEXT_PATH), own, Takes::Pieces, put_site_text)
        .post(&v1(TO_FILES_PATH), own, Takes::Json(SMALL), text_to_files)
        .post(&v1(EDIT_LINK_PATH), own, Takes::Nothing, set_edit_link)
        .revoke(&v1(EDIT_LINK_PATH), own, remove_edit_link)
        .get(&v1(SITE_FILES_PATH), read, list_site_files)
        .post(&v1(VERSIONS_PATH), own, Takes::Nothing, start_site_version)
        .post(
            &v1(ARCHIVE_PATH),
            own,
            Takes::Pieces,
            start_site_version_from_archive,
        )
        .delete(&v1(VERSION_PATH), own, drop_site_version)
        .post(
            &v1(PUBLISH_PATH),
            own,
            Takes::Json(SMALL),
            publish_site_version,
        )
        .get(&v1(VERSION_FILES_PATH), read, list_version_files)
        .put(&v1(VERSION_FILE_PATH), own, Takes::Pieces, put_site_file)
        .delete(&v1(VERSION_FILE_PATH), own, delete_site_file)
        .get(&v1(ADMIN_SITES_PATH), read_all, list_all_sites)
        .get(&v1(ADMIN_SITE_PATH), read_all, get_any_site)
        .delete(&v1(ADMIN_SITE_PATH), write_all, delete_any_site)
        .post(
            &v1(ADMIN_SITE_TAKE_DOWN_PATH),
            write_all,
            Takes::Nothing,
            take_any_site_down,
        )
        .post(
            &v1(PASS_KEYS_REPLACE_PATH),
            write_all,
            Takes::Nothing,
            replace_pass_keys,
        )
        .post(
            &v1(PRESUME_READ_PATH),
            write_all,
            Takes::Nothing,
            presume_texts_read,
        )
        .post(
            &v1(CONFIRM_UNREAD_PATH),
            write_all,
            Takes::Nothing,
            confirm_texts_unread,
        )
}

/// The routes of the limits of one account and of what all of them use (SF53, ADR 0053, ADR 0062). A limit is a number and gives no right, so a
/// write needs no step-up.
fn limits_table(endpoints: Endpoints) -> Endpoints {
    let read_account = Requirement::Permit(Permission::new(Area::Account, Level::Read));
    let read_users = Requirement::Permit(Permission::new(Area::AdminUsers, Level::Read));
    let write_users = Requirement::Permit(Permission::new(Area::AdminUsers, Level::Write));
    edit_link_table(anonymous_site_table(site_table(endpoints)))
        .get(&v1(OWN_LIMITS_PATH), read_account, get_own_limits)
        .get(&v1(USER_LIMITS_PATH), read_users, get_user_limits)
        .put(
            &v1(USER_LIMITS_PATH),
            write_users,
            Takes::Json(SMALL),
            put_user_limits,
        )
        .get(&v1(USAGE_PATH), read_users, list_account_usage)
        .get(&v1(DISK_PATH), read_users, get_disk_usage)
}

/// The routes of single sign-on (A-06, ADR 0043). A login is public like the one with a password. Linking and
/// unlinking change how the account is protected: the start of a link and a removal need a fresh step-up,
/// and only the session that began a link can finish it. The settings name who may log in and with which
/// role, so they need `admin:settings` and a write of them a step-up, like `smtp`.
fn oidc_table(endpoints: Endpoints) -> Endpoints {
    let read_settings = Requirement::Permit(Permission::new(Area::AdminSettings, Level::Read));
    let step_up_settings = Requirement::StepUp(Permission::new(Area::AdminSettings, Level::Write));
    let read_account = Requirement::Permit(Permission::new(Area::Account, Level::Read));
    let step_up_account = Requirement::StepUp(Permission::new(Area::Account, Level::Write));
    endpoints
        .get(&v1(OIDC_PATH), read_settings, get_oidc)
        .put(
            &v1(OIDC_PATH),
            step_up_settings,
            Takes::Json(PROVIDER),
            put_oidc,
        )
        .delete(&v1(OIDC_PATH), step_up_settings, delete_oidc)
        .post(
            &v1(OIDC_LOGIN_OPTIONS_PATH),
            Requirement::Public,
            Takes::Nothing,
            begin_oidc_login,
        )
        .post(
            &v1(OIDC_LOGIN_PATH),
            Requirement::Public,
            Takes::Json(PROVIDER_ANSWER),
            login_oidc,
        )
        .post(
            &v1(OIDC_ACCOUNT_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            create_oidc_account,
        )
        .post(
            &v1(OIDC_STEP_UP_OPTIONS_PATH),
            Requirement::Session.while_setting_up(),
            Takes::Nothing,
            begin_oidc_step_up,
        )
        .post(
            &v1(OIDC_STEP_UP_PATH),
            Requirement::Session.while_setting_up(),
            Takes::Json(PROVIDER_ANSWER),
            step_up_oidc,
        )
        .post(
            &v1(IDENTITY_OPTIONS_PATH),
            step_up_account,
            Takes::Nothing,
            begin_identity_link,
        )
        .post(
            &v1(IDENTITIES_PATH),
            Requirement::Session,
            Takes::Json(PROVIDER_ANSWER),
            link_identity,
        )
        .get(
            &v1(IDENTITIES_PATH),
            read_account.while_setting_up(),
            list_identities,
        )
        .delete(&v1(IDENTITY_PATH), step_up_account, unlink_identity)
}

/// The routes of passkeys (A-04, ADR 0031). A login is public like the one with a password. Adding
/// or removing a passkey changes how the account is protected, and a new name can make its owner remove the
/// wrong one: the start of a registration, a rename and a removal need a fresh step-up, and only the session that started a registration can finish it.
fn passkey_table(endpoints: Endpoints) -> Endpoints {
    let read_account = Requirement::Permit(Permission::new(Area::Account, Level::Read));
    let step_up_account = Requirement::StepUp(Permission::new(Area::Account, Level::Write));
    endpoints
        .post(
            &v1(PASSKEY_LOGIN_OPTIONS_PATH),
            Requirement::Public,
            Takes::Json(SMALL),
            begin_passkey_login,
        )
        .post(
            &v1(PASSKEY_LOGIN_PATH),
            Requirement::Public,
            Takes::Json(PASSKEY_ANSWER),
            login_passkey,
        )
        .post(
            &v1(PASSKEY_STEP_UP_OPTIONS_PATH),
            Requirement::Session,
            Takes::Nothing,
            begin_passkey_step_up,
        )
        .post(
            &v1(PASSKEY_STEP_UP_PATH),
            Requirement::Session,
            Takes::Json(PASSKEY_ANSWER),
            step_up_passkey,
        )
        .post(
            &v1(PASSKEY_OPTIONS_PATH),
            step_up_account.while_setting_up(),
            Takes::Nothing,
            begin_passkey_registration,
        )
        .post(
            &v1(PASSKEYS_PATH),
            Requirement::Session.while_setting_up(),
            Takes::Json(NEW_PASSKEY),
            add_passkey,
        )
        .get(
            &v1(PASSKEYS_PATH),
            read_account.while_setting_up(),
            list_passkeys,
        )
        .get(&v1(PASSKEY_PATH), read_account, get_passkey)
        .put(
            &v1(PASSKEY_PATH),
            step_up_account,
            Takes::Json(SMALL),
            put_passkey,
        )
        .delete(&v1(PASSKEY_PATH), step_up_account, delete_passkey)
}

/// The routes of API tokens and service accounts (A-08, ADR 0023): creating, changing and
/// rotating a token is `Requirement::Issue` (a fresh step-up for a session, the scope for a
/// token), and so is the role of a service account, which decides what its tokens may do (ADR 0046).
fn token_table(endpoints: Endpoints) -> Endpoints {
    let read_users = Requirement::Permit(Permission::new(Area::AdminUsers, Level::Read));
    let write_users = Requirement::Permit(Permission::new(Area::AdminUsers, Level::Write));
    let read_zones = Requirement::Permit(Permission::new(Area::AdminZones, Level::Read));
    let write_zones = Requirement::Permit(Permission::new(Area::AdminZones, Level::Write));
    let read_tokens = Requirement::Permit(Permission::new(Area::Tokens, Level::Read));
    let write_tokens = Requirement::Permit(Permission::new(Area::Tokens, Level::Write));
    let issue_tokens = Requirement::Issue(Permission::new(Area::Tokens, Level::Write));
    let read_all_tokens = Requirement::Permit(Permission::new(Area::AdminTokens, Level::Read));
    let write_all_tokens = Requirement::Permit(Permission::new(Area::AdminTokens, Level::Write));
    let issue_all_tokens = Requirement::Issue(Permission::new(Area::AdminTokens, Level::Write));
    let issue_users = Requirement::Issue(Permission::new(Area::AdminUsers, Level::Write));
    endpoints
        .get(&v1(TOKENS_PATH), read_tokens, list_own_tokens)
        .revoke(&v1(TOKENS_PATH), write_tokens, revoke_all_own_tokens)
        .get(&v1(TOKEN_PATH), read_tokens, get_own_token)
        .put(
            &v1(TOKEN_PATH),
            issue_tokens,
            Takes::Json(SMALL),
            put_own_token,
        )
        .revoke(&v1(TOKEN_PATH), write_tokens, revoke_own_token)
        .post(
            &v1(TOKEN_ROTATE_PATH),
            issue_tokens,
            Takes::Nothing,
            rotate_own_token,
        )
        .get(&v1(ADMIN_TOKENS_PATH), read_all_tokens, list_all_tokens)
        .get(&v1(USER_TOKENS_PATH), read_all_tokens, list_user_tokens)
        .delete(
            &v1(USER_TOKENS_PATH),
            write_all_tokens,
            revoke_all_user_tokens,
        )
        .get(&v1(USER_TOKEN_PATH), read_all_tokens, get_user_token)
        .put(
            &v1(USER_TOKEN_PATH),
            issue_all_tokens,
            Takes::Json(SMALL),
            put_user_token,
        )
        .delete(&v1(USER_TOKEN_PATH), write_all_tokens, revoke_user_token)
        .post(
            &v1(USER_TOKEN_ROTATE_PATH),
            issue_all_tokens,
            Takes::Nothing,
            rotate_user_token,
        )
        .get(
            &v1(SERVICE_ACCOUNTS_PATH),
            read_users,
            list_service_accounts,
        )
        .get(&v1(SERVICE_ACCOUNT_PATH), read_users, get_service_account)
        .put(
            &v1(SERVICE_ACCOUNT_PATH),
            issue_users,
            Takes::Json(SMALL),
            put_service_account,
        )
        .delete(
            &v1(SERVICE_ACCOUNT_PATH),
            write_users,
            delete_service_account,
        )
        .get(&v1(ZONES_PATH), read_zones, list_zones)
        .get(&v1(ZONE_PATH), read_zones, get_zone)
        .put(&v1(ZONE_PATH), write_zones, Takes::Json(ZONE), put_zone)
        .delete(&v1(ZONE_PATH), write_zones, delete_zone)
        .get(&v1(HELD_NAMES_PATH), read_zones, list_held_names)
        .delete(&v1(HELD_NAME_PATH), write_zones, release_held_name)
}

/// The routes of moderators: reports about sites, blocked sites and the blocklist (#55, ADR 0082 and 0084).
fn moderation_table(endpoints: Endpoints) -> Endpoints {
    let read_reports = Requirement::Permit(Permission::new(Area::Moderation, Level::Read));
    let handle_reports = Requirement::Permit(Permission::new(Area::Moderation, Level::Write));
    let read_blocklist = Requirement::Permit(Permission::new(Area::AdminBlocklist, Level::Read));
    let write_blocklist = Requirement::Permit(Permission::new(Area::AdminBlocklist, Level::Write));
    endpoints
        .get(&v1(REPORTS_PATH), read_reports, list_reports)
        .get(&v1(REPORT_PATH), read_reports, get_report)
        .post(
            &v1(HANDLE_REPORT_PATH),
            handle_reports,
            Takes::Json(MODERATION),
            handle_report,
        )
        .post(
            &v1(BAN_OWNER_PATH),
            Requirement::StepUp(Permission::new(Area::Moderation, Level::Write)),
            Takes::Json(SMALL),
            ban_reported_owner,
        )
        .get(&v1(SITE_BLOCKS_PATH), read_reports, list_site_blocks)
        .get(&v1(SITE_BLOCK_PATH), read_reports, get_site_block)
        .put(
            &v1(SITE_BLOCK_PATH),
            handle_reports,
            Takes::Json(MODERATION),
            put_site_block,
        )
        .delete(&v1(SITE_BLOCK_PATH), handle_reports, end_site_block)
        .get(&v1(BLOCKLIST_PATH), read_blocklist, list_blocklist)
        .get(
            &v1(BLOCKLIST_ENTRY_PATH),
            read_blocklist,
            get_blocklist_entry,
        )
        .put(
            &v1(BLOCKLIST_ENTRY_PATH),
            write_blocklist,
            Takes::Json(SMALL),
            put_blocklist_entry,
        )
        .delete(
            &v1(BLOCKLIST_ENTRY_PATH),
            write_blocklist,
            delete_blocklist_entry,
        )
        .delete(
            &v1(BLOCKLIST_SITE_PATH),
            write_blocklist,
            allow_site_content,
        )
}

/// The routes with a guard in front of each (what [`router`] serves).
#[must_use]
pub fn endpoints(state: AppState) -> Endpoints {
    table(Endpoints::guarded(state))
}

/// The declared routes (for the permissions document and the checks).
#[must_use]
pub fn declared_routes() -> Vec<Declared> {
    table(Endpoints::unguarded()).into_parts().1
}

/// The complete application. Middleware, from the outside in: metrics and access log,
/// security headers, panic guard, time limit, problem documents for bare router errors,
/// authentication with the CSRF checks (`auth::authenticate`, for every path including
/// unknown ones); in front of every route its guard from [`endpoints`].
pub fn router(state: AppState) -> Router {
    let (routes, _declared) = endpoints(state.clone()).into_parts();
    routes
        .fallback(not_found)
        .layer(from_fn_with_state(state.clone(), auth::authenticate))
        .layer(from_fn(problems_for_bare_errors))
        .layer(from_fn_with_state(state.clone(), timeout))
        .layer(CatchPanicLayer::custom(panic_response))
        .layer(from_fn(security_headers))
        .layer(from_fn_with_state(state.clone(), observe))
        .with_state(state)
}

/// Completes on SIGTERM (what `docker stop` sends) or Ctrl+C.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                let _received = signal.recv().await;
            }
            Err(_unsupported) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!(target: "stuffcloud::server", "shutdown signal received; finishing requests in flight");
}
