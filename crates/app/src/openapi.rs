//! The OpenAPI document, generated from the handlers (`utoipa`, SPEC 10.1).
//!
//! `stuffcloud-app openapi` prints it; CI compares the output with the committed
//! `docs/api/openapi.json` and regenerates the TypeScript client of `web/` from it, so a
//! handler change without a regenerated client fails `build`. `GET /api/v1/openapi.json`
//! serves the same document.

use std::sync::LazyLock;

use axum::body::Bytes;
use axum::http::HeaderName;
use axum::http::header::CONTENT_TYPE;
use utoipa::OpenApi;
use utoipa::openapi::OpenApi as Document;

use crate::account_data::{
    self, AccountExport, ExportedActor, ExportedEvent, ExportedHeldName, ExportedIdentity,
    ExportedLimits, ExportedLink, ExportedPasskey, ExportedProfile, ExportedSession, ExportedSite,
};
use crate::account_deletion::{self, AccountDeleted, DeletedData};
use crate::account_limits::{
    self, AccountLimitsDocument, AccountLimitsMeta, AccountLimitsWritten, LimitsInEffect,
    LimitsUsed, OwnLimits,
};
use crate::account_sign_in::{
    self, AccountSignInDocument, AccountSignInMeta, AccountSignInWritten, RemovedSignInWays,
};
use crate::account_usage::{self, AccountUsageList, DiskUsage};
use crate::accounts::{self, AccountProfile};
use crate::admin_accounts::{
    self, AdminAccountDocument, AdminAccountEnded, AdminAccountList, AdminAccountMeta,
    AdminAccountWritten,
};
use crate::anonymous_sites::{
    self, AnonymousHostingDocument, AnonymousSiteWritten, AnonymousZoneDocument,
};
use crate::audit_api::{self, AuditList, AuditRow};
use crate::blocklist::{
    self, BlocklistEntryDocument, BlocklistPage, BlocklistWritten, EntryCount, SiteContentAllowed,
};
use crate::edit_links::{self, EditLinkWritten};
use crate::health::{self, HealthStatus};
use crate::held_names::{self, HeldNameDocument, HeldNameList, HeldNameReleased};
use crate::hosting_loss::{HostingLostDocument, SitesLosingDocument, SitesReturningDocument};
use crate::identities::{IdentityDocument, IdentityList, IdentityRemoved};
use crate::invitations::{self, InvitationCreated, InvitationList, InvitationView, ResetLink};
use crate::mail_api::{self, Features};
use crate::metrics;
use crate::oidc_api::{self, IdentityLinked, NameRequired, ProviderRedirect};
use crate::passkey_api::{self, PasskeyAdded, PasskeyRegistrationOptions, PasskeyRequestOptions};
use crate::passkeys::{
    AuthenticatorRequirements, CreationOptions, CredentialReference, KeyParameters,
    PasskeyDocument, PasskeyList, PasskeyMeta, PasskeyUser, PasskeyWritten, RelyingPartyEntity,
    RequestOptions,
};
use crate::problem::ProblemBody;
use crate::report_files::Intake;
use crate::reports::{
    self, AppealDocument, BanDocument, HandlingDocument, OwnerBanned, ReasonCount,
    ReportCaseDocument, ReportCaseSummary, ReportDocument, ReportHandled, ReportList, ReportedSite,
};
use crate::resource::{FieldChange, ResourceMeta, WriteChange};
use crate::second_factor::{
    self, RecoveryCodes, RotatedSession, SecondFactorChallenge, SecondFactorState, StepUpState,
    TotpConfirmed, TotpEnrolment, TotpStatus,
};
use crate::secrets::{
    KeyStatus, RewrapResult, SecretFieldChange, SecretMeta, SecretState, SecretWriteChange,
    SecretsStatus, Unavailable, UnavailableSecret,
};
use crate::secrets_api;
use crate::session_list::{self, SessionEntry, SessionList};
use crate::sessions::{self, EndedSessions, SessionState, SessionTimes, SessionUser};
use crate::settings;
use crate::sign_in_changes::{self, SignInChangeEntry, SignInChanges};
use crate::site_archive;
use crate::site_blocks::{
    self, SiteBlockDocument, SiteBlockEnded, SiteBlockList, SiteBlockMeta, SiteBlockWritten,
};
use crate::site_conversions::{self, ConvertedFile, TextToFiles};
use crate::site_files::{self, FileDocument, FileList, FileWritten};
use crate::site_passwords::{self, PassKeysReplaced};
use crate::site_texts::{
    self, LinkedTextDocument, LinkedTextMeta, LinkedTextSpec, LinkedTextWritten, TextDocument,
    TextFileSpec, TextMeta, TextSpec, TextWritten,
};
use crate::sites::{
    self, HostingDocument, HostingZoneDocument, SiteDocument, SiteList, SiteMeta, SiteTextFacts,
    SiteWritten, UsageDocument, VersionDocument, VersionState,
};
use crate::stranded::{AffectedSiteDocument, AffectedSites, StrandingReason};
use crate::text_reads::{self, TextsPresumedRead};
use crate::token_api;
use crate::tokens::{
    ServiceAccountDocument, ServiceAccountList, ServiceAccountMeta, ServiceAccountWritten,
    TokenDocument, TokenList, TokenMeta, TokenRotated, TokenWritten, TokensRevoked,
};
use crate::zones::{self, ZoneDocument, ZoneList, ZoneMeta, ZoneWritten};
use stuffcloud_core::account::{
    InvitationRequest, LoginRequest, PasswordChangeRequest, PasswordResetRequest, RegisterRequest,
};
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::admin_account::{AccountState, AdminAccountSpec};
use stuffcloud_core::api_token::{ServiceAccountSpec, TokenSpec};
use stuffcloud_core::blocklist::{BlocklistEntry, EntryKind};
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::hosting_period::LossCause;
use stuffcloud_core::mail::ResetMailRequest;
use stuffcloud_core::moderation::{AppealRequest, BanOwnerRequest, HandleReportRequest, SiteBlock};
use stuffcloud_core::oidc_login::{ProviderAccountRequest, ProviderAnswer};
use stuffcloud_core::passkey::{
    AssertionAnswer, AttestationAnswer, NewCredential, PasskeyAssertionRequest,
    PasskeyLoginOptionsRequest, PasskeyRegistrationRequest, PasskeySpec, SignedCredential,
};
use stuffcloud_core::provider_only::AccountSignIn;
use stuffcloud_core::second_factor::{SecondFactorLoginRequest, StepUpRequest, TotpConfirmRequest};
use stuffcloud_core::secret::SecretField;
use stuffcloud_core::session::SignedInWith;
use stuffcloud_core::sign_in_change::SignInChange;
use stuffcloud_core::site_report::Reason;
use stuffcloud_core::site_request::{
    LifetimeRequest, NewAnonymousSiteRequest, NewSiteRequest, PublishRequest, SitePasswordRequest,
    SiteSpec, ToFilesRequest,
};
use stuffcloud_core::site_state::SiteState;
use stuffcloud_core::zone::{DerivedFrom, DerivedName, Zone};

/// The API description.
#[derive(Debug, OpenApi)]
#[openapi(
    info(
        title = "stuffcloud API",
        description = "LAN API of stuffcloud (ADR 0010). Errors are RFC 9457 problem details; resources follow the conventions of docs/adr/0010-api-first-and-configuration-as-code.md. Browser clients authenticate with the __Host-stuffcloud-session cookie; every write without an Authorization header needs an Origin header equal to the app address and the X-CSRF-Token header from GET /api/v1/auth/session (docs/api/problems.md#csrf-rejected). API clients send Authorization: Bearer <secret> of an API token (docs/adr/0023-api-tokens.md) and need neither.",
        license(name = "GPL-3.0-or-later", identifier = "GPL-3.0-or-later"),
    ),
    paths(
        health::live,
        health::ready,
        metrics::render,
        openapi_json,
        sessions::get_session,
        sessions::delete_session,
        sessions::delete_sessions,
        session_list::list_sessions,
        session_list::end_one_session,
        session_list::end_user_sessions,
        accounts::login,
        accounts::register,
        accounts::reset_password,
        mail_api::request_password_reset,
        mail_api::get_features,
        accounts::get_account,
        account_limits::get_own_limits,
        account_limits::get_user_limits,
        account_limits::put_user_limits,
        account_usage::list_account_usage,
        account_usage::get_disk_usage,
        account_deletion::delete_account,
        account_data::export_account,
        accounts::change_password,
        second_factor::get_second_factor,
        sign_in_changes::list_sign_in_changes,
        second_factor::begin_totp,
        second_factor::confirm_totp,
        second_factor::disable_totp,
        second_factor::regenerate_recovery_codes,
        second_factor::login_second_factor,
        second_factor::step_up,
        passkey_api::begin_passkey_login,
        passkey_api::login_passkey,
        passkey_api::begin_passkey_step_up,
        passkey_api::step_up_passkey,
        passkey_api::begin_passkey_registration,
        passkey_api::add_passkey,
        passkey_api::list_passkeys,
        passkey_api::get_passkey,
        passkey_api::put_passkey,
        passkey_api::delete_passkey,
        oidc_api::begin_oidc_login,
        oidc_api::login_oidc,
        oidc_api::create_oidc_account,
        oidc_api::begin_oidc_step_up,
        oidc_api::step_up_oidc,
        oidc_api::begin_identity_link,
        oidc_api::link_identity,
        oidc_api::list_identities,
        oidc_api::unlink_identity,
        invitations::create_invitation,
        invitations::list_invitations,
        invitations::revoke_invitation,
        invitations::create_reset_link,
        audit_api::list_audit_log,
        admin_accounts::list_users,
        admin_accounts::get_user,
        admin_accounts::put_user,
        admin_accounts::release_user_factor,
        account_sign_in::get_user_sign_in,
        account_sign_in::put_user_sign_in,
        account_deletion::delete_user,
        settings::get_reserved_names,
        settings::put_reserved_names,
        settings::delete_reserved_names,
        settings::get_signup,
        settings::put_signup,
        settings::delete_signup,
        settings::get_provider_only,
        settings::put_provider_only,
        settings::delete_provider_only,
        settings::get_required_factor,
        settings::put_required_factor,
        settings::delete_required_factor,
        settings::get_smtp,
        settings::put_smtp,
        settings::delete_smtp,
        settings::get_oidc,
        settings::put_oidc,
        settings::delete_oidc,
        secrets_api::get_secrets_status,
        secrets_api::rewrap_secrets,
        settings::get_appearance,
        settings::put_appearance,
        settings::delete_appearance,
        settings::get_legal,
        settings::put_legal,
        settings::delete_legal,
        settings::get_tool_switches,
        settings::put_tool_switches,
        settings::delete_tool_switches,
        settings::get_token_settings,
        settings::put_token_settings,
        settings::delete_token_settings,
        settings::get_lifetimes,
        settings::put_lifetimes,
        settings::delete_lifetimes,
        settings::get_text_settings,
        settings::put_text_settings,
        settings::delete_text_settings,
        settings::get_anonymous_site_settings,
        settings::get_blocklist_settings,
        settings::put_anonymous_site_settings,
        settings::put_blocklist_settings,
        settings::delete_anonymous_site_settings,
        settings::delete_blocklist_settings,
        settings::get_archive_settings,
        settings::put_archive_settings,
        settings::delete_archive_settings,
        settings::get_quotas,
        settings::put_quotas,
        settings::delete_quotas,
        token_api::list_own_tokens,
        token_api::revoke_all_own_tokens,
        token_api::get_own_token,
        token_api::put_own_token,
        token_api::revoke_own_token,
        token_api::rotate_own_token,
        token_api::list_all_tokens,
        token_api::list_user_tokens,
        token_api::revoke_all_user_tokens,
        token_api::get_user_token,
        token_api::put_user_token,
        token_api::revoke_user_token,
        token_api::rotate_user_token,
        token_api::list_service_accounts,
        token_api::get_service_account,
        token_api::put_service_account,
        token_api::delete_service_account,
        zones::list_zones,
        zones::get_zone,
        zones::put_zone,
        zones::delete_zone,
        held_names::list_held_names,
        held_names::release_held_name,
        sites::get_hosting,
        sites::list_sites,
        sites::create_site,
        sites::get_site,
        sites::put_site,
        sites::delete_site,
        sites::set_site_lifetime,
        sites::take_site_down,
        sites::appeal_site_block,
        sites::put_site_up,
        site_passwords::set_site_password,
        site_passwords::remove_site_password,
        site_passwords::replace_pass_keys,
        text_reads::presume_texts_read,
        text_reads::confirm_texts_unread,
        site_texts::get_site_text,
        site_texts::put_site_text,
        site_conversions::text_to_files,
        edit_links::set_edit_link,
        edit_links::remove_edit_link,
        site_texts::get_linked_text,
        site_texts::put_linked_text,
        site_files::list_site_files,
        site_files::start_site_version,
        site_archive::start_site_version_from_archive,
        site_files::drop_site_version,
        site_files::publish_site_version,
        site_files::list_version_files,
        site_files::put_site_file,
        site_files::delete_site_file,
        anonymous_sites::get_anonymous_hosting,
        anonymous_sites::create_anonymous_site,
        anonymous_sites::get_anonymous_site,
        anonymous_sites::delete_anonymous_site,
        anonymous_sites::set_anonymous_site_lifetime,
        anonymous_sites::take_anonymous_site_down,
        anonymous_sites::put_anonymous_site_up,
        anonymous_sites::start_anonymous_site_version,
        anonymous_sites::drop_anonymous_site_version,
        anonymous_sites::publish_anonymous_site_version,
        anonymous_sites::list_anonymous_version_files,
        anonymous_sites::put_anonymous_site_file,
        anonymous_sites::delete_anonymous_site_file,
        sites::list_all_sites,
        sites::get_any_site,
        sites::delete_any_site,
        sites::take_any_site_down,
        reports::list_reports,
        reports::get_report,
        reports::handle_report,
        reports::ban_reported_owner,
        site_blocks::list_site_blocks,
        site_blocks::get_site_block,
        site_blocks::put_site_block,
        site_blocks::end_site_block,
        blocklist::list_blocklist,
        blocklist::get_blocklist_entry,
        blocklist::put_blocklist_entry,
        blocklist::delete_blocklist_entry,
        blocklist::allow_site_content,
    ),
    components(schemas(
        HealthStatus,
        ProblemBody,
        Zone,
        ZoneDocument,
        ZoneList,
        ZoneMeta,
        ZoneWritten,
        HostingLostDocument,
        SitesLosingDocument,
        SitesReturningDocument,
        LossCause,
        HeldNameDocument,
        HeldNameList,
        HeldNameReleased,
        DerivedName,
        DerivedFrom,
        AffectedSites,
        AffectedSiteDocument,
        StrandingReason,
        Visibility,
        ResourceMeta,
        FieldChange,
        WriteChange,
        SecretField,
        SecretMeta,
        SecretState,
        SecretFieldChange,
        SecretWriteChange,
        SecretsStatus,
        KeyStatus,
        UnavailableSecret,
        Unavailable,
        RewrapResult,
        SessionState,
        SessionUser,
        SessionTimes,
        SessionEntry,
        SessionList,
        SignedInWith,
        EndedSessions,
        LoginRequest,
        RegisterRequest,
        PasswordResetRequest,
        PasswordChangeRequest,
        AccountProfile,
        SecondFactorLoginRequest,
        TotpConfirmRequest,
        StepUpRequest,
        AccountDeleted,
        DeletedData,
        AccountExport,
        ExportedProfile,
        ExportedPasskey,
        ExportedIdentity,
        ExportedSession,
        ExportedLink,
        ExportedSite,
        ExportedHeldName,
        ExportedLimits,
        AccountSignIn,
        AccountSignInDocument,
        AccountSignInMeta,
        AccountSignInWritten,
        RemovedSignInWays,
        AccountLimits,
        AccountLimitsDocument,
        AccountLimitsMeta,
        AccountLimitsWritten,
        LimitsInEffect,
        LimitsUsed,
        OwnLimits,
        AccountUsageList,
        DiskUsage,
        ExportedEvent,
        ExportedActor,
        SignInChanges,
        SignInChangeEntry,
        SignInChange,
        SecondFactorState,
        TotpStatus,
        TotpEnrolment,
        RecoveryCodes,
        TotpConfirmed,
        RotatedSession,
        SecondFactorChallenge,
        StepUpState,
        PasskeyLoginOptionsRequest,
        PasskeyAssertionRequest,
        SignedCredential,
        AssertionAnswer,
        PasskeyRegistrationRequest,
        NewCredential,
        AttestationAnswer,
        PasskeyRequestOptions,
        RequestOptions,
        CredentialReference,
        PasskeyRegistrationOptions,
        CreationOptions,
        RelyingPartyEntity,
        PasskeyUser,
        KeyParameters,
        AuthenticatorRequirements,
        PasskeySpec,
        PasskeyMeta,
        PasskeyDocument,
        PasskeyList,
        PasskeyAdded,
        PasskeyWritten,
        ProviderRedirect,
        ProviderAnswer,
        NameRequired,
        ProviderAccountRequest,
        IdentityDocument,
        IdentityList,
        IdentityLinked,
        IdentityRemoved,
        InvitationRequest,
        InvitationCreated,
        InvitationView,
        InvitationList,
        ResetLink,
        ResetMailRequest,
        Features,
        TokenSpec,
        TokenMeta,
        TokenDocument,
        TokenList,
        TokenWritten,
        TokenRotated,
        TokensRevoked,
        ServiceAccountSpec,
        ServiceAccountMeta,
        ServiceAccountDocument,
        ServiceAccountList,
        ServiceAccountWritten,
        AuditRow,
        AuditList,
        AdminAccountSpec,
        AccountState,
        AdminAccountMeta,
        AdminAccountDocument,
        AdminAccountList,
        AdminAccountEnded,
        AdminAccountWritten,
        HostingDocument,
        HostingZoneDocument,
        SiteSpec,
        SiteState,
        SiteMeta,
        SiteTextFacts,
        TextDocument,
        TextFileSpec,
        TextMeta,
        TextSpec,
        SiteDocument,
        SiteList,
        SiteWritten,
        UsageDocument,
        VersionDocument,
        VersionState,
        NewSiteRequest,
        LifetimeRequest,
        SitePasswordRequest,
        PassKeysReplaced,
        TextsPresumedRead,
        PublishRequest,
        FileDocument,
        FileList,
        FileWritten,
        EditLinkWritten,
        AnonymousHostingDocument,
        AnonymousZoneDocument,
        NewAnonymousSiteRequest,
        AnonymousSiteWritten,
        ConvertedFile,
        TextToFiles,
        TextWritten,
        ToFilesRequest,
        LinkedTextDocument,
        LinkedTextMeta,
        LinkedTextSpec,
        LinkedTextWritten,
        Reason,
        HandleReportRequest,
        BanOwnerRequest,
        BanDocument,
        OwnerBanned,
        SiteBlock,
        AppealRequest,
        AppealDocument,
        BlocklistLimits,
        SiteBlockDocument,
        SiteBlockMeta,
        SiteBlockWritten,
        BlocklistEntry,
        BlocklistEntryDocument,
        BlocklistPage,
        BlocklistWritten,
        EntryCount,
        EntryKind,
        SiteContentAllowed,
        Intake,
        ReportedSite,
        HandlingDocument,
        ReportDocument,
        ReasonCount,
        ReportCaseSummary,
        ReportCaseDocument,
        ReportList,
        ReportHandled,
        SiteBlockList,
        SiteBlockEnded,
    )),
    tags(
        (name = "operations", description = "Probes, metrics and the API description"),
        (name = "auth", description = "Sessions, the CSRF token, login with a second factor or a passkey, step-up, registration and password reset (SPEC 5.5 and 6)"),
        (name = "account", description = "The caller's own account: profile, password, authenticator, recovery codes and passkeys (SPEC 6)"),
        (name = "tokens", description = "The caller's own API tokens (SPEC 10.4, ADR 0023)"),
        (name = "admin", description = "Administration: the accounts of persons, the audit log, invitations, reset links, every account's API tokens, service accounts and the state of the stored secrets (SPEC 6, 10.2 and 10.4)"),
        (name = "zones", description = "The zones that sites are hosted on: who may host there, with which visibility, and reserved names (SPEC 5.2 and 10.3, ADR 0047)"),
        (name = "sites", description = "Hosted sites: create, send files, publish, extend, take offline and delete; and everybody's sites for admins (SPEC 8 and 9, ADR 0057)"),
        (name = "anonymous sites", description = "Sites without an account, for clients in the local network: make one, and with its key fill, publish, take down and delete it (SPEC 5.3 and 6, ADR 0083)"),
        (name = "moderation", description = "Reported sites and the block of a site, for moderators and admins (SPEC 8.6, ADR 0082)"),
        (name = "edit-link", description = "The text that an edit link opens, for whoever has the link and without an account (SPEC 8.1, ADR 0069)"),
        (name = "settings", description = "Instance-wide settings groups (SPEC 10.3)"),
    ),
)]
pub struct ApiDoc;

/// The document.
#[must_use]
pub fn document() -> Document {
    ApiDoc::openapi()
}

/// The document as pretty-printed JSON with a final line break (the committed form).
///
/// # Errors
///
/// Only if serialisation fails, which it does not for this document.
pub fn to_json() -> Result<String, serde_json::Error> {
    document().to_pretty_json().map(|mut json| {
        json.push('\n');
        json
    })
}

/// The document as it is sent, made once: it is large, and one for each client that takes it slowly was 2.7 MB of memory for each (#541).
static SENT: LazyLock<Bytes> = LazyLock::new(|| {
    // Serialising this document does not fail; an empty answer would fail the test of the route.
    Bytes::from(serde_json::to_vec(&document()).unwrap_or_default())
});

/// `GET /api/v1/openapi.json`.
#[utoipa::path(
    get,
    path = "/api/v1/openapi.json",
    tag = "operations",
    operation_id = "openapi",
    responses((status = 200, description = "This document", content_type = "application/json", body = Object)),
)]
pub async fn openapi_json() -> ([(HeaderName, &'static str); 1], Bytes) {
    ([(CONTENT_TYPE, "application/json")], SENT.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_document_is_in_memory_once() {
        let ([(name, value)], first) = openapi_json().await;
        assert_eq!((name, value), (CONTENT_TYPE, "application/json"));
        let (_, second) = openapi_json().await;
        assert_eq!(first.as_ptr(), second.as_ptr());
    }
}
