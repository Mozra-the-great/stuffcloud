//! RFC 9457 problem details, the only error format of the API (ADR 0010 decision 3).
//!
//! Every error response is `application/problem+json` with a stable `type` URI per kind of
//! problem (documented in `docs/api/problems.md`), the HTTP status, a title, an optional
//! detail sentence and, for validation problems, every invalid field with a JSON Pointer.
//! Internal errors never leak their cause to the client; it is logged instead.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use stuffcloud_core::field::FieldError;
use stuffcloud_core::unzip::ArchiveFault;
use stuffcloud_db::{CredentialKind, DbError};
use utoipa::ToSchema;

use crate::accounts::INVALID_CREDENTIALS;
use crate::auth::{edit_link_refused, session_ended, site_key_refused, token_ended, token_reduced};
use crate::held_time::Holder;
use crate::stranded::AffectedSites;

/// Media type of problem documents.
pub const PROBLEM_JSON: &str = "application/problem+json";

/// Prefix of every problem `type`: the section of `docs/api/problems.md` that explains it.
pub const TYPE_BASE: &str =
    "https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/api/problems.md#";

/// The kinds of problems, each with a stable `type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProblemKind {
    /// 400: a header or query parameter is invalid.
    BadRequest,
    /// 400: the body is not JSON.
    MalformedBody,
    /// 401: the request needs authentication the client did not provide.
    Unauthenticated,
    /// 401: a login failed. The same answer for an unknown account and a wrong password.
    InvalidCredentials,
    /// 403: the client is authenticated but may not do this.
    Forbidden,
    /// 403: the operation needs a recent confirmation of the password or a passkey (step-up, A-05).
    StepUpRequired,
    /// 403: the instance asks a second factor of this account, and it has none (ADR 0077).
    SecondFactorSetupRequired,
    /// 403: the time in which the account could set one up is over; an admin releases it (ADR 0080).
    SecondFactorOverdue,
    /// 403: the owner of the API token logs in through the provider only and has to do so again (ADR 0081).
    ProviderLoginRequired,
    /// 403: a state-changing request failed the `Origin` / CSRF checks (SPEC 5.5).
    CsrfRejected,
    /// 403: the sign-up mode does not allow this registration.
    SignupClosed,
    /// 403: too many wrong second-factor codes in a row; the authenticator app is locked until a
    /// recovery code is used or the operator resets the second factor (A-05, ADR 0020).
    SecondFactorLocked,
    /// 503: the server cannot encrypt or open the secret of an authenticator app, because its secrets
    /// key is missing or another one (#350). Not a wrong code: nothing was checked or counted.
    SecondFactorUnavailable,
    /// 404: no such resource or route.
    NotFound,
    /// 409: the request does not fit the state of the resource (for example a second
    /// authenticator while one is active).
    Conflict,
    /// 409: a site has something that is on the blocklist, so it does not go online (#55).
    ContentBlocked,
    /// 409: a limit of the instance is reached (for example pending invitations).
    LimitReached,
    /// 409: the change would leave the instance without an admin who can log in (A-09).
    LastAdmin,
    /// 409: the change would be one of the role or the state of the caller's own account (A-09).
    OwnAccount,
    /// 409: the instance has no mail set up (no `smtp` settings), so a feature that sends mail
    /// is not available.
    MailNotConfigured,
    /// 409: the app address cannot have passkeys (it is an IP address, or `http` and not on
    /// localhost, A-04).
    PasskeysUnavailable,
    /// 409: the instance has no single sign-on (no `oidc` settings).
    OidcNotConfigured,
    /// 503: the sign-in provider does not answer as it should (ADR 0043).
    ProviderUnavailable,
    /// 409: the sign-in provider does not say when a person logged in there, so nothing can rest on a new
    /// login (ADR 0054).
    ProviderWithoutLoginTime,
    /// 409: the passkey is the only way left to log in, so it is not removed (A-04).
    LastLoginMethod,
    /// 409: the account logs in through the provider only, so it gets no other way in (ADR 0081).
    ProviderOnly,
    /// 409: the account is not linked with the provider of the settings, so it cannot depend on it (ADR 0081).
    NoLinkedProvider,
    /// 409: without this factor nothing would be left to pass the second step that stays on (ADR 0042).
    LastSecondFactor,
    /// 409: the setting would ask a second factor of whoever changes it, who has none (ADR 0077).
    OwnSecondFactorMissing,
    /// 409: the instance has no usable secrets key, so no secret value can be stored (#152).
    SecretsNotConfigured,
    /// 409: a stored secret is kept while a field it is bound to changes; it has to be entered again
    /// (#152).
    SecretNeedsReentry,
    /// 409: sites are in the way of the change; the answer lists them (H-02).
    StrandedSites,
    /// 409: the name is a former address of the app, and the request did not confirm that it goes (SF53).
    FormerAppAddress,
    /// 409: this instance hosts no sites (no `STUFFCLOUD_SITES_DIR`, H-05).
    HostingNotConfigured,
    /// 409: an account has files of sites, and hosting is off, so nobody would delete them (#527).
    SiteFilesRemain,
    /// 409: this instance cannot ask for the password of a site (no `STUFFCLOUD_EDGE_DIR`, H-04).
    SitePasswordsNotConfigured,
    /// 409: this instance has no texts that can be read once (no `STUFFCLOUD_EDGE_MARKS_DIR`, #53).
    ReadOnceNotConfigured,
    /// 409: another site has the name, or had it until a short time ago (H-05).
    NameTaken,
    /// 409: nobody can have the name (H-05).
    NameReserved,
    /// 405: the route exists but not with this method.
    MethodNotAllowed,
    /// 411: an upload has to say its size before it begins (H-05).
    LengthRequired,
    /// 412: an `If-Match` / `If-None-Match` precondition failed.
    PreconditionFailed,
    /// 428: the request has to say with `If-Match` what it is about.
    PreconditionRequired,
    /// 413: the body is larger than the limit.
    PayloadTooLarge,
    /// 415: the body is not `application/json`.
    UnsupportedMediaType,
    /// 422: the document has invalid fields (all of them are listed).
    ValidationFailed,
    /// 422: a site cannot have what is in the archive, or it is none (#52, ADR 0065).
    ArchiveRefused,
    /// 429: too many attempts; the `Retry-After` header says when to try again.
    TooManyRequests,
    /// 500: the stored document of a resource does not have its shape; a write replaces it (#457).
    UnreadableDocument,
    /// 500: an internal error (details only in the log).
    Internal,
    /// 503: the service is not ready (database unavailable or not migrated).
    NotReady,
    /// 503: the change is saved, but the web server may still serve a site that it took away (ADR 0050).
    StillServed,
    /// 503: the storage of the sites cannot be used at the moment (H-05).
    StorageUnavailable,
    /// 503: the request took longer than the time limit.
    Timeout,
    /// Any other status, for responses produced outside the handlers.
    Other(StatusCode),
}

impl ProblemKind {
    /// The HTTP status.
    #[must_use]
    pub const fn status(self) -> StatusCode {
        match self {
            Self::BadRequest | Self::MalformedBody => StatusCode::BAD_REQUEST,
            Self::Unauthenticated | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            Self::Forbidden
            | Self::StepUpRequired
            | Self::SecondFactorSetupRequired
            | Self::SecondFactorOverdue
            | Self::ProviderLoginRequired
            | Self::CsrfRejected
            | Self::SignupClosed
            | Self::SecondFactorLocked => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Conflict
            | Self::ContentBlocked
            | Self::LimitReached
            | Self::LastAdmin
            | Self::OwnAccount
            | Self::MailNotConfigured
            | Self::PasskeysUnavailable
            | Self::OidcNotConfigured
            | Self::ProviderWithoutLoginTime
            | Self::LastLoginMethod
            | Self::ProviderOnly
            | Self::NoLinkedProvider
            | Self::LastSecondFactor
            | Self::OwnSecondFactorMissing
            | Self::SecretsNotConfigured
            | Self::SecretNeedsReentry
            | Self::StrandedSites
            | Self::FormerAppAddress
            | Self::HostingNotConfigured
            | Self::SiteFilesRemain
            | Self::SitePasswordsNotConfigured
            | Self::ReadOnceNotConfigured
            | Self::NameTaken
            | Self::NameReserved => StatusCode::CONFLICT,
            Self::LengthRequired => StatusCode::LENGTH_REQUIRED,
            Self::TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::PreconditionFailed => StatusCode::PRECONDITION_FAILED,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::ValidationFailed | Self::ArchiveRefused => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Internal | Self::UnreadableDocument => StatusCode::INTERNAL_SERVER_ERROR,
            Self::NotReady
            | Self::StillServed
            | Self::StorageUnavailable
            | Self::Timeout
            | Self::SecondFactorUnavailable
            | Self::ProviderUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Other(status) => status,
        }
    }

    /// The anchor in `docs/api/problems.md`; `None` for [`ProblemKind::Other`], whose
    /// `type` is `about:blank` (RFC 9457, section 4.2.1).
    #[must_use]
    pub const fn slug(self) -> Option<&'static str> {
        match self {
            Self::BadRequest => Some("bad-request"),
            Self::MalformedBody => Some("malformed-body"),
            Self::Unauthenticated => Some("unauthenticated"),
            Self::InvalidCredentials => Some("invalid-credentials"),
            Self::SignupClosed => Some("signup-closed"),
            Self::SecondFactorLocked => Some("second-factor-locked"),
            Self::SecondFactorUnavailable => Some("second-factor-unavailable"),
            Self::Conflict => Some("conflict"),
            Self::ContentBlocked => Some("content-blocked"),
            Self::LimitReached => Some("limit-reached"),
            Self::LastAdmin => Some("last-admin"),
            Self::OwnAccount => Some("own-account"),
            Self::MailNotConfigured => Some("mail-not-configured"),
            Self::PasskeysUnavailable => Some("passkeys-unavailable"),
            Self::OidcNotConfigured => Some("oidc-not-configured"),
            Self::ProviderUnavailable => Some("provider-unavailable"),
            Self::ProviderWithoutLoginTime => Some("provider-without-login-time"),
            Self::LastLoginMethod => Some("last-login-method"),
            Self::ProviderOnly => Some("provider-only"),
            Self::NoLinkedProvider => Some("no-linked-provider"),
            Self::LastSecondFactor => Some("last-second-factor"),
            Self::OwnSecondFactorMissing => Some("own-second-factor-missing"),
            Self::SecretsNotConfigured => Some("secrets-not-configured"),
            Self::SecretNeedsReentry => Some("secret-needs-reentry"),
            Self::StrandedSites => Some("stranded-sites"),
            Self::FormerAppAddress => Some("former-app-address"),
            Self::HostingNotConfigured => Some("hosting-not-configured"),
            Self::SiteFilesRemain => Some("site-files-remain"),
            Self::SitePasswordsNotConfigured => Some("site-passwords-not-configured"),
            Self::ReadOnceNotConfigured => Some("read-once-not-configured"),
            Self::NameTaken => Some("name-taken"),
            Self::NameReserved => Some("name-reserved"),
            Self::LengthRequired => Some("length-required"),
            Self::StorageUnavailable => Some("storage-unavailable"),
            Self::TooManyRequests => Some("too-many-requests"),
            Self::Forbidden => Some("forbidden"),
            Self::StepUpRequired => Some("step-up-required"),
            Self::SecondFactorSetupRequired => Some("second-factor-setup-required"),
            Self::SecondFactorOverdue => Some("second-factor-overdue"),
            Self::ProviderLoginRequired => Some("provider-login-required"),
            Self::CsrfRejected => Some("csrf-rejected"),
            Self::NotFound => Some("not-found"),
            Self::MethodNotAllowed => Some("method-not-allowed"),
            Self::PreconditionFailed => Some("precondition-failed"),
            Self::PreconditionRequired => Some("precondition-required"),
            Self::PayloadTooLarge => Some("payload-too-large"),
            Self::UnsupportedMediaType => Some("unsupported-media-type"),
            Self::ValidationFailed => Some("validation-failed"),
            Self::ArchiveRefused => Some("archive-refused"),
            Self::UnreadableDocument => Some("unreadable-document"),
            Self::Internal => Some("internal"),
            Self::NotReady => Some("not-ready"),
            Self::StillServed => Some("still-served"),
            Self::Timeout => Some("timeout"),
            Self::Other(_) => None,
        }
    }

    /// The `type` URI.
    #[must_use]
    pub fn type_uri(self) -> String {
        self.slug().map_or_else(
            || "about:blank".to_owned(),
            |slug| format!("{TYPE_BASE}{slug}"),
        )
    }

    /// The `title`: the same for every occurrence of the kind.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::BadRequest => "Bad request",
            Self::MalformedBody => "Malformed body",
            Self::Unauthenticated => "Authentication required",
            Self::InvalidCredentials => "Invalid credentials",
            Self::SignupClosed => "Sign-up closed",
            Self::SecondFactorLocked => "Second factor locked",
            Self::SecondFactorUnavailable => "Second factor unavailable",
            Self::Conflict => "Conflict",
            Self::ContentBlocked => "Content blocked",
            Self::LimitReached => "Limit reached",
            Self::LastAdmin => "Last admin",
            Self::OwnAccount => "Own account",
            Self::MailNotConfigured => "Mail not configured",
            Self::PasskeysUnavailable => "Passkeys unavailable",
            Self::OidcNotConfigured => "Single sign-on not configured",
            Self::ProviderUnavailable => "Sign-in provider unavailable",
            Self::ProviderWithoutLoginTime => "Sign-in provider without login time",
            Self::LastLoginMethod => "Last login method",
            Self::ProviderOnly => "Login through the provider only",
            Self::NoLinkedProvider => "Not linked with the provider",
            Self::LastSecondFactor => "Last second factor",
            Self::OwnSecondFactorMissing => "Own second factor missing",
            Self::SecretsNotConfigured => "Secrets not configured",
            Self::SecretNeedsReentry => "Secret has to be entered again",
            Self::StrandedSites => "Sites in the way",
            Self::FormerAppAddress => "Former address of the app",
            Self::HostingNotConfigured => "Hosting not configured",
            Self::SiteFilesRemain => "Files of sites remain",
            Self::SitePasswordsNotConfigured => "Site passwords not configured",
            Self::ReadOnceNotConfigured => "Reading once not configured",
            Self::NameTaken => "Name taken",
            Self::NameReserved => "Name reserved",
            Self::LengthRequired => "Length required",
            Self::StorageUnavailable => "Storage unavailable",
            Self::TooManyRequests => "Too many requests",
            Self::Forbidden => "Forbidden",
            Self::StepUpRequired => "Step-up required",
            Self::SecondFactorSetupRequired => "Second factor setup required",
            Self::SecondFactorOverdue => "Second factor overdue",
            Self::ProviderLoginRequired => "Login through the provider required",
            Self::CsrfRejected => "Cross-site request refused",
            Self::NotFound => "Not found",
            Self::MethodNotAllowed => "Method not allowed",
            Self::PreconditionFailed => "Precondition failed",
            Self::PreconditionRequired => "Precondition required",
            Self::PayloadTooLarge => "Payload too large",
            Self::UnsupportedMediaType => "Unsupported media type",
            Self::ValidationFailed => "Validation failed",
            Self::ArchiveRefused => "Archive refused",
            Self::UnreadableDocument => "Unreadable document",
            Self::Internal => "Internal error",
            Self::NotReady => "Not ready",
            Self::StillServed => "Saved, but maybe still served",
            Self::Timeout => "Request timed out",
            Self::Other(status) => status.canonical_reason().unwrap_or("Error"),
        }
    }
}

/// A problem details document (RFC 9457).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Problem)]
pub struct ProblemBody {
    /// Stable identifier of the kind of problem (a URI).
    #[serde(rename = "type")]
    pub type_uri: String,
    /// Short summary, the same for every occurrence of the kind.
    pub title: String,
    /// The HTTP status code.
    pub status: u16,
    /// Explanation of this occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Every invalid field (validation problems only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
    /// The sites that are in the way of the change (`stranded-sites` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affected_sites: Option<AffectedSites>,
    /// The entry of an archive that is at fault (`archive-refused` and `limit-reached`): its path in the archive, cut when it
    /// is long. It is whatever the archive says, so show it as text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// What is wrong with an archive (`archive-refused` only), for a text in another language than `detail`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<ArchiveFault>,
}

/// An error response of the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    kind: ProblemKind,
    detail: Option<String>,
    errors: Vec<FieldError>,
    retry_after: Option<u64>,
    refusal: Option<&'static str>,
    about: Option<About>,
}

/// The entry of an archive that is at fault, and what is wrong with the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AboutArchive {
    entry: Option<String>,
    reason: Option<ArchiveFault>,
}

/// What a problem is about; never two of them.
#[derive(Debug, Clone, PartialEq, Eq)]
enum About {
    /// Sites in the way.
    Sites(AffectedSites),
    /// An archive. In a box, because every answer of the API has room for the largest of these.
    Archive(Box<AboutArchive>),
}

impl Problem {
    /// A problem without detail.
    #[must_use]
    pub const fn new(kind: ProblemKind) -> Self {
        Self {
            kind,
            detail: None,
            errors: Vec::new(),
            retry_after: None,
            refusal: None,
            about: None,
        }
    }

    /// A problem with a detail sentence.
    #[must_use]
    pub fn with_detail(kind: ProblemKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: Some(detail.into()),
            errors: Vec::new(),
            retry_after: None,
            refusal: None,
            about: None,
        }
    }

    /// A validation problem listing every invalid field.
    #[must_use]
    pub fn validation(errors: Vec<FieldError>) -> Self {
        Self {
            kind: ProblemKind::ValidationFailed,
            detail: Some(format!(
                "{} invalid field{}",
                errors.len(),
                if errors.len() == 1 { "" } else { "s" }
            )),
            errors,
            retry_after: None,
            refusal: None,
            about: None,
        }
    }

    /// A refused attempt that may be repeated after `wait_ms` milliseconds: 429 with a
    /// `Retry-After` header in whole seconds (rounded up, at least 1).
    #[must_use]
    pub fn too_many_requests(wait_ms: i64) -> Self {
        Self::retry_later(wait_ms, "too many attempts")
    }

    /// The server is too busy to check a password now (the hashing queue is full): the same
    /// 429 with `Retry-After`, with a detail that says why. Nothing was checked or counted.
    #[must_use]
    pub fn busy(wait_ms: i64) -> Self {
        Self::retry_later(wait_ms, "the server is busy checking other passwords")
    }

    /// The authenticator app of the account is paused after wrong codes in a row: the same 429
    /// with `Retry-After`, with a detail that says why and that a recovery code works. Nothing
    /// was checked or counted.
    #[must_use]
    pub fn second_factor_paused(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many wrong codes in a row, so the authenticator app is paused (a recovery code still works)",
        )
    }

    /// The authenticator app of the account reached the cap of wrong codes in 24 hours (ADR 0020
    /// addendum, #289): the same 429 with `Retry-After`, with a detail that says why and that a
    /// recovery code works. Nothing was checked or counted.
    #[must_use]
    pub fn second_factor_capped(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many wrong codes in the last 24 hours, so the authenticator app is paused (a recovery code still works)",
        )
    }

    /// The authenticator app of the account is locked after wrong codes in a row. Nothing was
    /// checked or counted.
    #[must_use]
    pub fn second_factor_locked() -> Self {
        Self::with_detail(
            ProblemKind::SecondFactorLocked,
            "too many wrong codes in a row, so the authenticator app is locked: use a recovery code, or ask the operator to reset the second factor",
        )
    }

    /// The secret of an authenticator app cannot be opened: the client learns that it is the server
    /// and what works instead. Nothing was checked or counted. The reason is for the log
    /// ([`crate::second_factor`]).
    #[must_use]
    pub fn second_factor_unavailable() -> Self {
        Self::with_detail(
            ProblemKind::SecondFactorUnavailable,
            "the server cannot check codes of authenticator apps at the moment; this is not about the code, and nothing was counted: use a recovery code, or ask the operator",
        )
    }

    /// A new authenticator app cannot be stored for the same reason.
    #[must_use]
    pub fn enrolment_unavailable() -> Self {
        Self::with_detail(
            ProblemKind::SecondFactorUnavailable,
            "the server cannot set up authenticator apps at the moment; ask the operator",
        )
    }

    /// The same answer with a `Retry-After` header: before that it is given without trying.
    #[must_use]
    pub fn retry_in(mut self, wait_ms: i64) -> Self {
        self.retry_after = Some(whole_seconds(wait_ms));
        self
    }

    /// Too many mails are waiting to be sent: the same 429 with `Retry-After`. Nothing was
    /// queued or counted against an account.
    #[must_use]
    pub fn mail_busy(wait_ms: i64) -> Self {
        Self::retry_later(wait_ms, "the server has too many mails waiting")
    }

    /// One API token sent more requests than its pace allows (A-08): the same 429 with
    /// `Retry-After`. The request was not handled.
    #[must_use]
    pub fn token_rate(wait_ms: i64) -> Self {
        Self::retry_later(wait_ms, "this API token sent too many requests")
    }

    /// The client address sent too many API tokens that do not exist (#300): the same 429 with
    /// `Retry-After`. The token of this request was not looked up; it is none of the live ones.
    #[must_use]
    pub fn token_guesses(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many requests with unknown, revoked or expired API tokens from this address",
        )
    }

    /// The account made too many sites in a short time (H-05): the same 429 with `Retry-After`.
    #[must_use]
    pub fn site_rate(wait_ms: i64) -> Self {
        Self::retry_later(wait_ms, "this account made too many sites in a short time")
    }

    /// The account changed too much on its sites in a short time (#503): the same 429 with `Retry-After`.
    #[must_use]
    pub fn site_write_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "this account made too many changes to its sites in a short time. Taking a site offline, deleting it and dropping a version always work",
        )
    }

    /// Too many files sent or removed by one account in a short time (#503): the same 429.
    #[must_use]
    pub fn file_write_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "this account sent or removed too many files in a short time. Every directory and what came out of archives count too. Dropping a version always works",
        )
    }

    /// The same for an archive, before anything of it was read (#544).
    #[must_use]
    pub fn archive_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "this account sent or removed too many files in a short time, and what came out of its archives counts too. Nothing of this archive was unpacked. Once an archive begins this does not end it, so send the same one again later. Versions that are there can be published meanwhile",
        )
    }

    /// Somebody held answers with a text for too long (#51): the same 429.
    #[must_use]
    pub(crate) fn text_answer_rate(who: Holder, wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            &format!("{who} took answers with a text too slowly, or read too many in a short time"),
        )
    }

    /// Somebody was at sending texts for too long.
    #[must_use]
    pub(crate) fn text_body_rate(who: Holder, wait_ms: i64) -> Self {
        Self::retry_later(wait_ms, &format!("{who} sent texts too slowly"))
    }

    /// Too many changes through the edit links of the texts of one account in a short time (ADR 0069): the same 429.
    #[must_use]
    pub(crate) fn edit_link_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many changes came through the edit links of the same owner in a short time",
        )
    }

    /// Too many sites were made without an account from one line or network in a short time (#54): the same 429.
    #[must_use]
    pub(crate) fn stranger_site_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many sites were made without an account from your network in a short time",
        )
    }

    /// The same for changes of such sites.
    #[must_use]
    pub(crate) fn stranger_write_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many changes to sites without an account came from your network in a short time. Taking such a site offline, deleting it and dropping a version always work",
        )
    }

    /// The same for their files.
    #[must_use]
    pub(crate) fn stranger_file_rate(wait_ms: i64) -> Self {
        Self::retry_later(
            wait_ms,
            "too many files for sites without an account were sent or removed from your network in a short time. Every directory counts too. Dropping a version always works",
        )
    }

    /// No upload and no request for files can begin before another one ends (H-05): the same 429, and a guess at when.
    #[must_use]
    pub fn places(reason: &str) -> Self {
        Self::retry_later(PLACE_WAIT_MS, reason)
    }

    fn retry_later(wait_ms: i64, reason: &str) -> Self {
        let seconds = whole_seconds(wait_ms);
        Self {
            kind: ProblemKind::TooManyRequests,
            detail: Some(format!(
                "{reason}; try again in {seconds} second{}",
                if seconds == 1 { "" } else { "s" }
            )),
            errors: Vec::new(),
            retry_after: Some(seconds),
            refusal: None,
            about: None,
        }
    }

    /// The same answer, marked as a refusal that has to leave a trace: `rule` is a name from the fixed
    /// set in [`crate::access`]. The client never sees it (#367).
    #[must_use]
    pub const fn refused_by(mut self, rule: &'static str) -> Self {
        self.refusal = Some(rule);
        self
    }

    /// The same answer with the sites that are in the way ([`crate::stranded`]).
    #[must_use]
    pub fn with_sites(mut self, sites: AffectedSites) -> Self {
        self.about = Some(About::Sites(sites));
        self
    }

    /// The same answer with the entry of an archive that it is about.
    #[must_use]
    pub fn with_entry(mut self, entry: Option<String>) -> Self {
        let reason = None;
        self.about = Some(About::Archive(Box::new(AboutArchive { entry, reason })));
        self
    }

    /// The same answer with what is wrong with an archive, and the entry that is at fault when it is one.
    #[must_use]
    pub fn with_fault(mut self, reason: ArchiveFault, entry: Option<String>) -> Self {
        let reason = Some(reason);
        self.about = Some(About::Archive(Box::new(AboutArchive { entry, reason })));
        self
    }

    /// The rule of a refusal that has to be counted and audited ([`Problem::refused_by`]).
    #[must_use]
    pub const fn refusal(&self) -> Option<&'static str> {
        self.refusal
    }

    /// The `Retry-After` value in seconds, if the problem has one.
    #[must_use]
    pub const fn retry_after(&self) -> Option<u64> {
        self.retry_after
    }

    /// An internal error: `cause` goes to the log, the client only learns that it happened.
    #[must_use]
    pub fn internal(cause: &dyn std::fmt::Display) -> Self {
        tracing::error!(target: "stuffcloud::error", error = %cause, "internal error");
        Self::new(ProblemKind::Internal)
    }

    /// The stored document of a resource does not have its shape: it was changed outside the app, or by
    /// another version of it. It is no secret what to do about it, so unlike [`Problem::internal`] the
    /// answer says that; the cause is only in the log, because some documents are public. The log says which
    /// document it is, where the parser stopped and why, but not its message: that quotes what is stored, which may
    /// be a secret (#477).
    #[must_use]
    pub fn unreadable(kind: &str, key: &str, cause: &serde_json::Error) -> Self {
        tracing::error!(
            target: "stuffcloud::error",
            kind,
            key,
            line = cause.line(),
            column = cause.column(),
            cause = ?cause.classify(),
            "a stored document cannot be read"
        );
        Self::with_detail(
            ProblemKind::UnreadableDocument,
            "the stored document cannot be read: PUT replaces it, DELETE removes it, and a PUT with dry_run=true shows what of it is lost",
        )
    }

    /// The answer to an error of the database: 401 when the credential of the request ended while it
    /// ran ([`DbError::CredentialEnded`], the one place that maps it, #327), 403 when its API token
    /// lost a permission meanwhile ([`DbError::PermissionsReduced`], #334) or its account has to set up a
    /// second factor since ([`DbError::SecondFactorMissing`], ADR 0077) or its time for that is over
    /// ([`DbError::SecondFactorOverdue`], ADR 0080), 409 when the account logs in through the provider only and the write would have
    /// given it another way in ([`DbError::ProviderOnly`], ADR 0081), the 401 of a failed login
    /// when it would have started a session for a disabled account, otherwise an internal error.
    #[must_use]
    pub fn database(error: &DbError) -> Self {
        match error {
            DbError::CredentialEnded(CredentialKind::Session) => session_ended(),
            DbError::CredentialEnded(CredentialKind::Token) => token_ended(),
            DbError::CredentialEnded(CredentialKind::EditLink) => edit_link_refused(),
            DbError::CredentialEnded(CredentialKind::SiteKey) => site_key_refused(),
            DbError::PermissionsReduced => token_reduced(),
            DbError::SecondFactorMissing(kind) => {
                Self::factor_missing(*kind == CredentialKind::Token)
            }
            DbError::SecondFactorOverdue => Self::factor_overdue(),
            DbError::ProviderOnly => Self::provider_only(),
            // Whatever proved who the person is: the answer does not say that the account exists.
            DbError::AccountDisabled(_) => {
                Self::with_detail(ProblemKind::InvalidCredentials, INVALID_CREDENTIALS)
            }
            other => Self::internal(other),
        }
    }

    /// The answer to an account that needs a second factor and has none, also when that began while the
    /// request ran (ADR 0077). An API token (`to_token`) is not told that the account has none: whoever found the
    /// token need not read that the password alone opens the account.
    #[must_use]
    pub fn factor_missing(to_token: bool) -> Self {
        let detail = if to_token {
            "this API token waits: the owner of the account has to log in in a browser and do what the page asks first, then the token works again; nothing was changed"
        } else {
            "this instance asks a second factor of this account, and it has none: set up an authenticator app (POST /api/v1/account/totp) or a passkey (POST /api/v1/account/passkeys/options) in a browser session first; nothing was changed"
        };
        Self::with_detail(ProblemKind::SecondFactorSetupRequired, detail)
    }

    /// The answer to somebody who has proved who they are, by a login or with a session from before, and whose time to set up a second
    /// factor is over (ADR 0080). Nobody else gets it: it says that the account exists.
    #[must_use]
    pub fn factor_overdue() -> Self {
        Self::with_detail(
            ProblemKind::SecondFactorOverdue,
            "this instance asks a second factor of this account, and the time for setting one up is over: the account is locked until an admin releases it; nothing was changed",
        )
    }

    /// The answer to a write that would give an account another way in than the provider it is restricted to (ADR 0081). Only the person
    /// itself, an admin or the operator can get it.
    #[must_use]
    pub fn provider_only() -> Self {
        Self::with_detail(
            ProblemKind::ProviderOnly,
            "this account logs in through the sign-in provider only: it gets no password, reset link, passkey or authenticator app until an admin (PUT /api/v1/admin/users/{login}/sign-in) or the operator (stuffcloud-app user sign-in <login> any) lifts that; nothing was changed",
        )
    }

    /// The answer to an API token whose owner has to log in through the provider again (ADR 0081).
    #[must_use]
    pub fn provider_login_required() -> Self {
        Self::with_detail(
            ProblemKind::ProviderLoginRequired,
            "this API token waits: its owner has to log in through the sign-in provider in a browser, then the token works again; nothing was changed",
        )
    }

    /// The kind.
    #[must_use]
    pub const fn kind(&self) -> ProblemKind {
        self.kind
    }

    /// The document that is sent.
    #[must_use]
    pub fn body(&self) -> ProblemBody {
        let (affected_sites, entry, reason) = match &self.about {
            Some(About::Sites(sites)) => (Some(sites.clone()), None, None),
            Some(About::Archive(about)) => (None, about.entry.clone(), about.reason),
            None => (None, None, None),
        };
        ProblemBody {
            type_uri: self.kind.type_uri(),
            title: self.kind.title().to_owned(),
            status: self.kind.status().as_u16(),
            detail: self.detail.clone(),
            errors: self.errors.clone(),
            affected_sites,
            entry,
            reason,
        }
    }
}

/// When to ask again for a place for an upload or a request for files: they have no end that is known before.
const PLACE_WAIT_MS: i64 = 5000;

/// A wait as `Retry-After` has it: rounded up, at least 1.
fn whole_seconds(wait_ms: i64) -> u64 {
    u64::try_from(wait_ms).unwrap_or(0).div_ceil(1000).max(1)
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let body = serde_json::to_vec(&self.body()).unwrap_or_default();
        let mut response = (self.kind.status(), body).into_response();
        let headers = response.headers_mut();
        let _previous = headers.insert(CONTENT_TYPE, HeaderValue::from_static(PROBLEM_JSON));
        let _previous = headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(seconds) = self.retry_after {
            let _previous = headers.insert(RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use stuffcloud_core::field::{FieldErrorCode, JsonPointer};

    use super::*;

    const ALL: [ProblemKind; 55] = [
        ProblemKind::BadRequest,
        ProblemKind::MalformedBody,
        ProblemKind::Unauthenticated,
        ProblemKind::InvalidCredentials,
        ProblemKind::Forbidden,
        ProblemKind::StepUpRequired,
        ProblemKind::SecondFactorSetupRequired,
        ProblemKind::SecondFactorOverdue,
        ProblemKind::ProviderLoginRequired,
        ProblemKind::ProviderOnly,
        ProblemKind::NoLinkedProvider,
        ProblemKind::CsrfRejected,
        ProblemKind::SignupClosed,
        ProblemKind::SecondFactorLocked,
        ProblemKind::SecondFactorUnavailable,
        ProblemKind::NotFound,
        ProblemKind::Conflict,
        ProblemKind::ContentBlocked,
        ProblemKind::LimitReached,
        ProblemKind::LastAdmin,
        ProblemKind::OwnAccount,
        ProblemKind::MailNotConfigured,
        ProblemKind::OidcNotConfigured,
        ProblemKind::ProviderUnavailable,
        ProblemKind::ProviderWithoutLoginTime,
        ProblemKind::PasskeysUnavailable,
        ProblemKind::LastLoginMethod,
        ProblemKind::LastSecondFactor,
        ProblemKind::OwnSecondFactorMissing,
        ProblemKind::SecretsNotConfigured,
        ProblemKind::SecretNeedsReentry,
        ProblemKind::StrandedSites,
        ProblemKind::FormerAppAddress,
        ProblemKind::HostingNotConfigured,
        ProblemKind::SiteFilesRemain,
        ProblemKind::SitePasswordsNotConfigured,
        ProblemKind::ReadOnceNotConfigured,
        ProblemKind::NameTaken,
        ProblemKind::NameReserved,
        ProblemKind::LengthRequired,
        ProblemKind::StorageUnavailable,
        ProblemKind::MethodNotAllowed,
        ProblemKind::PreconditionFailed,
        ProblemKind::PreconditionRequired,
        ProblemKind::PayloadTooLarge,
        ProblemKind::UnsupportedMediaType,
        ProblemKind::ValidationFailed,
        ProblemKind::ArchiveRefused,
        ProblemKind::TooManyRequests,
        ProblemKind::UnreadableDocument,
        ProblemKind::Internal,
        ProblemKind::NotReady,
        ProblemKind::StillServed,
        ProblemKind::Timeout,
        ProblemKind::Other(StatusCode::IM_A_TEAPOT),
    ];

    /// The kinds of an account that logs in through the provider only, in a table of their own.
    const OF_RESTRICTED: [ProblemKind; 3] = [
        ProblemKind::ProviderLoginRequired,
        ProblemKind::ProviderOnly,
        ProblemKind::NoLinkedProvider,
    ];

    /// The mark of a refusal is for the server only (#367).
    #[tokio::test]
    async fn the_rule_of_a_refusal_is_not_in_the_answer() {
        let plain = Problem::with_detail(ProblemKind::Forbidden, "no");
        assert_eq!(plain.refusal(), None);
        let marked = plain.clone().refused_by("some_rule");
        assert_eq!(marked.refusal(), Some("some_rule"));
        let body = |problem: Problem| async move {
            to_bytes(problem.into_response().into_body(), usize::MAX)
                .await
                .unwrap()
        };
        assert_eq!(body(marked).await, body(plain).await);
    }

    #[test]
    fn statuses_titles_and_types_of_a_restricted_account() {
        let of = |kind: ProblemKind| (kind.status().as_u16(), kind.title(), kind.slug());
        assert_eq!(
            OF_RESTRICTED.map(of),
            [
                (
                    403,
                    "Login through the provider required",
                    Some("provider-login-required")
                ),
                (
                    409,
                    "Login through the provider only",
                    Some("provider-only")
                ),
                (
                    409,
                    "Not linked with the provider",
                    Some("no-linked-provider")
                ),
            ]
        );
        assert!(OF_RESTRICTED.iter().all(|kind| ALL.contains(kind)));
    }

    #[test]
    fn statuses_titles_and_types() {
        let table: Vec<(u16, &str, String)> = ALL
            .iter()
            .filter(|kind| !OF_RESTRICTED.contains(kind))
            .map(|k| (k.status().as_u16(), k.title(), k.type_uri()))
            .collect();
        let t = |slug: &str| format!("{TYPE_BASE}{slug}");
        assert_eq!(
            table,
            vec![
                (400, "Bad request", t("bad-request")),
                (400, "Malformed body", t("malformed-body")),
                (401, "Authentication required", t("unauthenticated")),
                (401, "Invalid credentials", t("invalid-credentials")),
                (403, "Forbidden", t("forbidden")),
                (403, "Step-up required", t("step-up-required")),
                (
                    403,
                    "Second factor setup required",
                    t("second-factor-setup-required")
                ),
                (403, "Second factor overdue", t("second-factor-overdue")),
                (403, "Cross-site request refused", t("csrf-rejected")),
                (403, "Sign-up closed", t("signup-closed")),
                (403, "Second factor locked", t("second-factor-locked")),
                (
                    503,
                    "Second factor unavailable",
                    t("second-factor-unavailable"),
                ),
                (404, "Not found", t("not-found")),
                (409, "Conflict", t("conflict")),
                (409, "Content blocked", t("content-blocked")),
                (409, "Limit reached", t("limit-reached")),
                (409, "Last admin", t("last-admin")),
                (409, "Own account", t("own-account")),
                (409, "Mail not configured", t("mail-not-configured")),
                (
                    409,
                    "Single sign-on not configured",
                    t("oidc-not-configured")
                ),
                (
                    503,
                    "Sign-in provider unavailable",
                    t("provider-unavailable")
                ),
                (
                    409,
                    "Sign-in provider without login time",
                    t("provider-without-login-time")
                ),
                (409, "Passkeys unavailable", t("passkeys-unavailable")),
                (409, "Last login method", t("last-login-method")),
                (409, "Last second factor", t("last-second-factor")),
                (
                    409,
                    "Own second factor missing",
                    t("own-second-factor-missing")
                ),
                (409, "Secrets not configured", t("secrets-not-configured")),
                (
                    409,
                    "Secret has to be entered again",
                    t("secret-needs-reentry")
                ),
                (409, "Sites in the way", t("stranded-sites")),
                (409, "Former address of the app", t("former-app-address")),
                (409, "Hosting not configured", t("hosting-not-configured")),
                (409, "Files of sites remain", t("site-files-remain")),
                (
                    409,
                    "Site passwords not configured",
                    t("site-passwords-not-configured")
                ),
                (
                    409,
                    "Reading once not configured",
                    t("read-once-not-configured")
                ),
                (409, "Name taken", t("name-taken")),
                (409, "Name reserved", t("name-reserved")),
                (411, "Length required", t("length-required")),
                (503, "Storage unavailable", t("storage-unavailable")),
                (405, "Method not allowed", t("method-not-allowed")),
                (412, "Precondition failed", t("precondition-failed")),
                (428, "Precondition required", t("precondition-required")),
                (413, "Payload too large", t("payload-too-large")),
                (415, "Unsupported media type", t("unsupported-media-type")),
                (422, "Validation failed", t("validation-failed")),
                (422, "Archive refused", t("archive-refused")),
                (429, "Too many requests", t("too-many-requests")),
                (500, "Unreadable document", t("unreadable-document")),
                (500, "Internal error", t("internal")),
                (503, "Not ready", t("not-ready")),
                (503, "Saved, but maybe still served", t("still-served")),
                (503, "Request timed out", t("timeout")),
                (418, "I'm a teapot", "about:blank".to_owned()),
            ]
        );
    }

    #[test]
    fn other_status_without_a_reason_phrase() {
        let kind = ProblemKind::Other(StatusCode::from_u16(599).unwrap());
        assert_eq!(kind.title(), "Error");
        assert_eq!(kind.slug(), None);
    }

    #[test]
    fn every_documented_type_has_a_section_in_problems_md() {
        let doc = include_str!("../../../docs/api/problems.md");
        for kind in ALL {
            if let Some(slug) = kind.slug() {
                assert!(
                    doc.contains(&format!("<a id=\"{slug}\"></a>")),
                    "docs/api/problems.md lacks the anchor {slug}"
                );
            }
        }
    }

    #[test]
    fn validation_detail_counts_fields() {
        let error = FieldError::new(JsonPointer::root(), FieldErrorCode::InvalidType, "x");
        assert_eq!(
            Problem::validation(vec![error.clone()])
                .body()
                .detail
                .as_deref(),
            Some("1 invalid field")
        );
        assert_eq!(
            Problem::validation(vec![error.clone(), error])
                .body()
                .detail
                .as_deref(),
            Some("2 invalid fields")
        );
        assert_eq!(
            Problem::validation(vec![]).body().detail.as_deref(),
            Some("0 invalid fields")
        );
    }

    #[tokio::test]
    async fn response_is_problem_json() {
        let problem = Problem::validation(vec![FieldError::new(
            JsonPointer::root().key("names").index(0),
            FieldErrorCode::InvalidValue,
            "bad",
        )]);
        assert_eq!(problem.kind(), ProblemKind::ValidationFailed);
        let response = problem.into_response();
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(response.headers()[CONTENT_TYPE], PROBLEM_JSON);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": format!("{TYPE_BASE}validation-failed"),
                "title": "Validation failed",
                "status": 422,
                "detail": "1 invalid field",
                "errors": [{"pointer": "/names/0", "code": "invalid_value", "detail": "bad"}]
            })
        );
    }

    #[tokio::test]
    async fn optional_members_are_omitted() {
        let response = Problem::new(ProblemKind::NotFound).into_response();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": format!("{TYPE_BASE}not-found"),
                "title": "Not found",
                "status": 404
            })
        );
        let with_detail = Problem::with_detail(ProblemKind::BadRequest, "why").body();
        assert_eq!(with_detail.detail.as_deref(), Some("why"));
    }

    #[tokio::test]
    async fn too_many_requests_says_when_to_retry() {
        for (wait, seconds, detail) in [
            (1, 1, "too many attempts; try again in 1 second"),
            (1000, 1, "too many attempts; try again in 1 second"),
            (1001, 2, "too many attempts; try again in 2 seconds"),
            (0, 1, "too many attempts; try again in 1 second"),
            (-5, 1, "too many attempts; try again in 1 second"),
        ] {
            let problem = Problem::too_many_requests(wait);
            assert_eq!(problem.retry_after(), Some(seconds), "{wait}");
            assert_eq!(problem.body().detail.as_deref(), Some(detail));
            let response = problem.into_response();
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            assert_eq!(
                response.headers()[RETRY_AFTER],
                seconds.to_string().as_str()
            );
        }
        let token = Problem::token_rate(1);
        assert_eq!(token.kind(), ProblemKind::TooManyRequests);
        assert_eq!(token.retry_after(), Some(1));
        assert_eq!(
            token.body().detail.as_deref(),
            Some("this API token sent too many requests; try again in 1 second")
        );
        let guesses = Problem::token_guesses(1001);
        assert_eq!(guesses.kind(), ProblemKind::TooManyRequests);
        assert_eq!(guesses.retry_after(), Some(2));
        assert_eq!(
            guesses.body().detail.as_deref(),
            Some(
                "too many requests with unknown, revoked or expired API tokens from this address; try again in 2 seconds"
            )
        );
        let paused = Problem::second_factor_paused(61_000);
        assert_eq!(paused.kind(), ProblemKind::TooManyRequests);
        assert_eq!(paused.retry_after(), Some(61));
        assert_eq!(
            paused.body().detail.as_deref(),
            Some(
                "too many wrong codes in a row, so the authenticator app is paused (a recovery code still works); try again in 61 seconds"
            )
        );
        let capped = Problem::second_factor_capped(86_399_001);
        assert_eq!(capped.kind(), ProblemKind::TooManyRequests);
        assert_eq!(capped.retry_after(), Some(86_400));
        assert_eq!(
            capped.body().detail.as_deref(),
            Some(
                "too many wrong codes in the last 24 hours, so the authenticator app is paused (a recovery code still works); try again in 86400 seconds"
            )
        );
        assert_eq!(Problem::second_factor_capped(1).retry_after(), Some(1));
        let busy = Problem::busy(1500);
        assert_eq!(busy.kind(), ProblemKind::TooManyRequests);
        assert_eq!(busy.retry_after(), Some(2));
        assert_eq!(
            busy.body().detail.as_deref(),
            Some("the server is busy checking other passwords; try again in 2 seconds")
        );
        assert_eq!(
            Problem::busy(1000).body().detail.as_deref(),
            Some("the server is busy checking other passwords; try again in 1 second")
        );
        assert_eq!(Problem::new(ProblemKind::NotFound).retry_after(), None);
        let plain = Problem::new(ProblemKind::NotFound).into_response();
        assert!(plain.headers().get(RETRY_AFTER).is_none());
    }

    #[tokio::test]
    async fn a_locked_second_factor_is_a_403_with_the_way_out() {
        let problem = Problem::second_factor_locked();
        assert_eq!(problem.kind(), ProblemKind::SecondFactorLocked);
        assert_eq!(problem.retry_after(), None);
        assert_eq!(
            problem.body().detail.as_deref(),
            Some(
                "too many wrong codes in a row, so the authenticator app is locked: use a recovery code, or ask the operator to reset the second factor"
            )
        );
        let response = problem.into_response();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(response.headers().get(RETRY_AFTER).is_none());
        assert_eq!(response.headers()[CONTENT_TYPE], PROBLEM_JSON);
    }

    #[test]
    fn a_credential_that_ended_is_unauthenticated_and_every_other_database_error_internal() {
        for (kind, detail) in [
            (CredentialKind::Session, "the session has ended"),
            (
                CredentialKind::Token,
                "the API token of this request was revoked, rotated or has expired while it ran",
            ),
        ] {
            let problem = Problem::database(&DbError::CredentialEnded(kind));
            assert_eq!(problem.kind(), ProblemKind::Unauthenticated);
            assert_eq!(problem.body().detail.as_deref(), Some(detail));
        }
        let reduced = Problem::database(&DbError::PermissionsReduced);
        assert_eq!(reduced.kind(), ProblemKind::Forbidden);
        assert_eq!(
            reduced.body().detail.as_deref(),
            Some(
                "the API token of this request lost permissions while it ran (its scopes were narrowed or the role of its account was lowered); nothing was changed"
            )
        );
        for (kind, start) in [
            (
                CredentialKind::Session,
                "this instance asks a second factor of this account, and it has none: set up",
            ),
            (CredentialKind::Token, "this API token waits: the owner"),
        ] {
            let missing = Problem::database(&DbError::SecondFactorMissing(kind));
            assert_eq!(missing.kind(), ProblemKind::SecondFactorSetupRequired);
            let detail = missing.body().detail.unwrap();
            assert!(detail.starts_with(start), "{detail}");
        }
        let overdue = Problem::database(&DbError::SecondFactorOverdue);
        assert_eq!(overdue.kind(), ProblemKind::SecondFactorOverdue);
        assert_eq!(
            overdue.body().detail.as_deref(),
            Some(
                "this instance asks a second factor of this account, and the time for setting one up is over: the account is locked until an admin releases it; nothing was changed"
            )
        );
        let provider_only = Problem::database(&DbError::ProviderOnly);
        assert_eq!(provider_only.kind(), ProblemKind::ProviderOnly);
        assert_eq!(
            provider_only.body().detail.as_deref(),
            Some(
                "this account logs in through the sign-in provider only: it gets no password, reset link, passkey or authenticator app until an admin (PUT /api/v1/admin/users/{login}/sign-in) or the operator (stuffcloud-app user sign-in <login> any) lifts that; nothing was changed"
            )
        );
        let waits = Problem::provider_login_required();
        assert_eq!(waits.kind(), ProblemKind::ProviderLoginRequired);
        assert_eq!(
            waits.body().detail.as_deref(),
            Some(
                "this API token waits: its owner has to log in through the sign-in provider in a browser, then the token works again; nothing was changed"
            )
        );
        let other = Problem::database(&DbError::UnknownUser(3));
        assert_eq!(other.kind(), ProblemKind::Internal);
        assert_eq!(other.body().detail, None);
    }

    #[tokio::test]
    async fn an_unavailable_second_factor_is_a_503_that_hides_the_reason() {
        for (problem, detail) in [
            (
                Problem::second_factor_unavailable(),
                "the server cannot check codes of authenticator apps at the moment; this is not about the code, and nothing was counted: use a recovery code, or ask the operator",
            ),
            (
                Problem::enrolment_unavailable(),
                "the server cannot set up authenticator apps at the moment; ask the operator",
            ),
        ] {
            assert_eq!(problem.kind(), ProblemKind::SecondFactorUnavailable);
            assert_eq!(problem.body().detail.as_deref(), Some(detail));
            assert_eq!(problem.retry_after(), None);
            let held = problem.clone().retry_in(1001);
            assert_eq!(held.body(), problem.body());
            assert_eq!(held.retry_after(), Some(2));
            let response = held.into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(response.headers()[RETRY_AFTER], "2");
        }
    }

    #[test]
    fn internal_hides_the_cause() {
        let problem = Problem::internal(&"disk on fire");
        assert_eq!(problem.kind(), ProblemKind::Internal);
        assert_eq!(problem.body().detail, None);
    }
}
