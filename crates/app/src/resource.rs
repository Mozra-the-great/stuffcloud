//! The resource conventions of ADR 0010 (decision 3), built once for every resource:
//!
//! - `GET` returns the writable shape plus a read-only `meta` object and a strong `ETag`;
//! - `PUT` creates or replaces with the full writable shape, idempotently, and answers
//!   `created` (201), `updated` or `unchanged` (200) with a field-level diff; an unchanged
//!   write changes nothing, not even a timestamp, and adds no audit row;
//! - `DELETE` removes the resource (404 when there is none);
//! - writes honour `If-Match` and `If-None-Match` (412 when they fail) and `?dry_run=true`
//!   (everything runs, nothing changes, the answer says what would happen);
//! - a `PUT` with `?managed=true|false` sets or clears the mark "managed as code" (ADR 0010 addendum):
//!   shown in `meta`, kept by every other write, never a reason to refuse one;
//! - bodies must be `application/json`, unknown fields other than `meta` are refused, and
//!   every invalid field comes back in one RFC 9457 problem;
//! - a secret field ([`Writable::SECRETS`], #152) is stored encrypted in the same transaction;
//!   `meta.secrets` says that and when it was set, `secrets` in the answer to a write what happened
//!   to it, and nothing ever says the value.
//!
//! A resource type only supplies its writable shape ([`Writable`]) and a thin handler per
//! method; see `settings.rs`.

use std::collections::BTreeMap;
use std::error::Error;

use axum::body::{Body, to_bytes};
use axum::http::header::{CONTENT_TYPE, ETAG, IF_MATCH, IF_NONE_MATCH};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use http_body_util::LengthLimitError;
use serde::Serialize;
use serde_json::Value;
use stuffcloud_core::body::{BodyError, Writable, canonical, parse_writable};
use stuffcloud_core::etag::Condition;
use stuffcloud_core::field::JsonPointer;
use stuffcloud_core::query::{ResourceQuery, WriteQuery};
use stuffcloud_core::secret::{REDACTED, SecretField, shown};
use stuffcloud_db::{
    Change, DeleteOutcome, Document, FactorDemand, LostLogins, Preconditions, PutOutcome,
    SecretWrite, Stored, StoredSecret, WriteContext,
};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use utoipa::ToSchema;
use zeroize::Zeroizing;

use crate::auth::Authentication;
use crate::problem::{Problem, ProblemKind};
use crate::request_body::limit_of;
use crate::request_places::NotAwaited;
use crate::secrets::{
    SecretFieldChange, SecretMeta, SecretWriteChange, Vault, refused, secret_writes, secrets_meta,
};
use crate::state::AppState;
use crate::stranded::stranded;

/// The read-only part of a resource document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ResourceMeta {
    /// Internal id; never needed to address the resource.
    pub id: i64,
    /// The strong entity tag, exactly as in the `ETag` header (with quotes).
    #[schema(example = "\"3f2a9c0b7d1e4a5f8b6c2d0e9f1a7b3c\"")]
    pub etag: String,
    /// Creation time (RFC 3339, UTC).
    pub created_at: String,
    /// Time of the last change (RFC 3339, UTC).
    pub updated_at: String,
    /// The stored secrets of the resource by field name (for `{"stored": true}`): that and when each
    /// was set, and whether it can be used. Absent when there are none.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, SecretMeta>,
    /// `true`: the resource is managed as code, so a change by hand lasts only until the configuration
    /// is applied again. Warn before such a change; nothing is refused. Set and cleared with
    /// `?managed=true|false` of a `PUT`. Absent: it is not.
    #[serde(skip_serializing_if = "is_false")]
    pub managed: bool,
}

/// For `skip_serializing_if`, which hands out a reference.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// A resource as `GET` returns it: the writable shape plus `meta`.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Envelope<T: ToSchema> {
    /// The writable fields.
    #[serde(flatten)]
    pub body: T,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: ResourceMeta,
}

/// What a write did (or would do, in a dry run).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WriteChange {
    /// The resource was created.
    Created,
    /// The resource was replaced with different content.
    Updated,
    /// The resource already had this content; nothing changed.
    Unchanged,
    /// The resource was deleted.
    Deleted,
}

impl From<Change> for WriteChange {
    fn from(change: Change) -> Self {
        match change {
            Change::Created => Self::Created,
            Change::Updated => Self::Updated,
            Change::Unchanged => Self::Unchanged,
            Change::Deleted => Self::Deleted,
        }
    }
}

/// One changed field.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct FieldChange {
    /// JSON Pointer of the field.
    pub pointer: String,
    /// Value before the write (absent when the resource did not exist).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// Value after the write (absent for a delete).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// The accounts that lose their login through the provider, because the issuer changes or goes (ADR 0054).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct LostLoginsDocument {
    /// How many are linked with the old issuer and not with the new one.
    #[schema(example = 12)]
    pub accounts: u32,
    /// How many of them have neither a password nor a passkey: they need a reset link to get in again. A
    /// passkey that was made for another address of the app is counted as one, although it does not work.
    #[schema(example = 3)]
    pub without_other_login: u32,
}

impl From<LostLogins> for LostLoginsDocument {
    fn from(lost: LostLogins) -> Self {
        Self {
            accounts: lost.accounts,
            without_other_login: lost.without_other_login,
        }
    }
}

/// How many accounts the settings group `second-factor` is about (ADR 0077).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct FactorDemandDocument {
    /// How many have to set up a second factor before they can do anything else: the setting asks one of them, their
    /// password alone logs in, and they have none. Disabled accounts are counted too.
    #[schema(example = 12)]
    pub to_set_up: u32,
    /// How many the setting asks one of, and which are left alone because they have no password here: they log in
    /// through the sign-in provider, or not at all yet.
    #[schema(example = 3)]
    pub without_password: u32,
    /// How many of `to_set_up` are locked at once, because their time to set one up was used up before (ADR 0080).
    #[schema(example = 0)]
    pub locked: u32,
}

impl From<FactorDemand> for FactorDemandDocument {
    fn from(demand: FactorDemand) -> Self {
        Self {
            to_set_up: demand.to_set_up,
            without_password: demand.without_password,
            locked: demand.locked,
        }
    }
}

/// The answer to a write.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct WriteResult<T: ToSchema> {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// Every field that changed (or would change). When the stored document was changed outside the app, also what
    /// is lost of it: each field that is unknown, or one entry with an empty pointer when it is no JSON object.
    /// A value that may be a secret shows as `[redacted]`.
    pub diff: Vec<FieldChange>,
    /// What happened (or would happen) to each stored secret; absent when none was touched. A new
    /// value is always `set` or `replaced`, never compared with the stored one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<SecretFieldChange>,
    /// The accounts that can no longer log in through the sign-in provider after the write. Only for the
    /// settings group `oidc`, when its issuer changes or the group is deleted; absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lost_logins: Option<LostLoginsDocument>,
    /// How many accounts have to set up a second factor after the write. Only for the settings group
    /// `second-factor`, and absent when it is deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub factor_demand: Option<FactorDemandDocument>,
    /// The resource after the write; absent after a delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<Envelope<T>>,
}

/// Formats Unix milliseconds as RFC 3339 (UTC).
///
/// # Errors
///
/// An internal problem for a time outside the representable range.
pub fn rfc3339(millis: i64) -> Result<String, Problem> {
    i128::from(millis)
        .checked_mul(1_000_000)
        .and_then(|nanos| OffsetDateTime::from_unix_timestamp_nanos(nanos).ok())
        .and_then(|time| time.format(&Rfc3339).ok())
        .ok_or_else(|| Problem::internal(&format_args!("timestamp {millis} out of range")))
}

/// The value of the `ETag` header for a stored resource.
#[must_use]
pub fn etag_header(stored: &Stored) -> String {
    format!("\"{}\"", stored.etag)
}

/// `meta` of a stored resource.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn meta(
    vault: &Vault,
    stored: &Stored,
    secrets: &[StoredSecret],
) -> Result<ResourceMeta, Problem> {
    Ok(ResourceMeta {
        secrets: secrets_meta(vault, secrets)?,
        ..plain_meta(stored)?
    })
}

/// `meta` of a resource that has no secrets.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub(crate) fn plain_meta(stored: &Stored) -> Result<ResourceMeta, Problem> {
    Ok(ResourceMeta {
        id: stored.id,
        etag: etag_header(stored),
        created_at: rfc3339(stored.created_at)?,
        updated_at: rfc3339(stored.updated_at)?,
        secrets: BTreeMap::new(),
        managed: stored.managed,
    })
}

/// A stored resource as the typed document `GET` returns.
///
/// # Errors
///
/// The problem `unreadable-document` when the stored body no longer parses: it was changed outside the
/// app, or by another version of it. `kind` and `key` name it in the log.
pub fn envelope<T: Writable + ToSchema>(
    vault: &Vault,
    (kind, key): (&str, &str),
    stored: &Stored,
    secrets: &[StoredSecret],
) -> Result<Envelope<T>, Problem> {
    let body: T = serde_json::from_str(&stored.body)
        .map_err(|error| Problem::unreadable(kind, key, &error))?;
    Ok(Envelope {
        body,
        meta: meta(vault, stored, secrets)?,
    })
}

/// The field-level diff between two bodies (`None`: the resource does not exist).
#[must_use]
pub fn diff(fields: &[&str], before: Option<&Value>, after: Option<&Value>) -> Vec<FieldChange> {
    fields
        .iter()
        .filter_map(|field| {
            let old = before.and_then(|value| value.get(field)).cloned();
            let new = after.and_then(|value| value.get(field)).cloned();
            (old != new).then(|| FieldChange {
                pointer: format!("/{field}"),
                before: old,
                after: new,
            })
        })
        .collect()
}

/// The stored body before a write, for its difference. A body that is no JSON was not written by the
/// app; it counts as none, so that the write which replaces or removes it is not answered with an
/// error after it was done (#395).
fn parse_stored(stored: Option<&Stored>) -> Option<Value> {
    serde_json::from_str(&stored?.body).ok()
}

/// What is lost of a stored document besides the fields of `T`, which the app never writes (#477): every
/// unknown field by its name. When it is no JSON object at all, one entry with the pointer of the whole document
/// says that something was there that has no fields to list.
///
/// The value of an unknown field is shown only when `T` has no secret: it may be one under a wrong name.
fn lost<T: Writable>(previous: Option<&Stored>, before: Option<&Value>) -> Vec<FieldChange> {
    let entry = |pointer: JsonPointer, before: Value| FieldChange {
        pointer: pointer.as_str().to_owned(),
        before: Some(before),
        after: None,
    };
    let redacted = || Value::String(REDACTED.to_owned());
    let root = JsonPointer::root();
    match before {
        Some(Value::Object(members)) => members
            .iter()
            .filter(|(name, _)| !T::FIELDS.contains(&name.as_str()))
            .map(|(name, value)| {
                let value = if T::SECRETS.is_empty() {
                    value.clone()
                } else {
                    redacted()
                };
                entry(root.key(name), value)
            })
            .collect(),
        _ => previous
            .map(|_not_an_object| entry(root, redacted()))
            .into_iter()
            .collect(),
    }
}

/// The stored body with nothing of a secret in it, whoever wrote it ([`shown`]).
fn without_secrets<T: Writable>(mut body: Value) -> Value {
    for slot in T::SECRETS {
        if let Some(value) = body.get_mut(slot.field) {
            *value = shown(value);
        }
    }
    body
}

/// What a write changes: the fields, what is lost of a document that was changed outside the app, and the
/// mark "managed as code". `after` is the document and the mark after the write, `None` for a delete.
pub(crate) fn changes<T: Writable>(
    previous: Option<&Stored>,
    after: Option<(&Value, bool)>,
) -> Vec<FieldChange> {
    let before = parse_stored(previous).map(without_secrets::<T>);
    let mut changes = diff(
        T::FIELDS,
        before.as_ref(),
        after.map(|(document, _)| document),
    );
    changes.extend(lost::<T>(previous, before.as_ref()));
    let was = previous.map(|old| old.managed);
    let is = after.map(|(_, managed)| managed);
    if was.unwrap_or(false) != is.unwrap_or(false) {
        changes.push(FieldChange {
            pointer: "/meta/managed".to_owned(),
            before: was.map(Value::Bool),
            after: is.map(Value::Bool),
        });
    }
    changes
}

/// Reads one precondition header; repeated header lines form one list (RFC 9110, 5.3).
fn condition(headers: &HeaderMap, name: &HeaderName) -> Result<Option<Condition>, Problem> {
    let mut values = Vec::new();
    for value in headers.get_all(name) {
        let text = value.to_str().map_err(|_not_ascii| {
            Problem::with_detail(
                ProblemKind::BadRequest,
                format!("{name} must be visible ASCII"),
            )
        })?;
        values.push(text);
    }
    if values.is_empty() {
        return Ok(None);
    }
    Condition::parse(&values.join(", "))
        .map(Some)
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, format!("{name}: {error}")))
}

/// The `If-Match` / `If-None-Match` preconditions of a request.
///
/// # Errors
///
/// A 400 problem for a malformed header.
pub fn preconditions(headers: &HeaderMap) -> Result<Preconditions, Problem> {
    Ok(Preconditions {
        if_match: condition(headers, &IF_MATCH)?,
        if_none_match: condition(headers, &IF_NONE_MATCH)?,
    })
}

/// The query string of a write.
///
/// # Errors
///
/// A 400 problem naming the bad parameter.
pub fn write_query(parts: &Parts) -> Result<WriteQuery, Problem> {
    WriteQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))
}

/// The query string of the `PUT` of a resource that can be managed as code.
///
/// # Errors
///
/// A 400 problem naming the bad parameter.
pub(crate) fn resource_query(parts: &Parts) -> Result<ResourceQuery, Problem> {
    ResourceQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))
}

/// Refuses bodies that are not JSON (`application/json` or a `+json` type).
///
/// # Errors
///
/// A 415 problem.
pub fn require_json(headers: &HeaderMap) -> Result<(), Problem> {
    let essence = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase());
    match essence.as_deref() {
        Some(media)
            if media == "application/json"
                || (media.starts_with("application/") && media.ends_with("+json")) =>
        {
            Ok(())
        }
        _ => Err(Problem::with_detail(
            ProblemKind::UnsupportedMediaType,
            "the body must be JSON (Content-Type: application/json)",
        )),
    }
}

/// Reads the body up to the limit of the route ([`crate::request_body`]).
///
/// # Errors
///
/// A 413 problem when the body is larger, a 503 problem when it comes too slowly, a 429 problem when another request needed the place, a 400 problem when it
/// does not arrive whole, as from a client that hangs up.
pub async fn read_body(parts: &Parts, body: Body) -> Result<Vec<u8>, Problem> {
    let limit = limit_of(parts);
    to_bytes(body, limit).await.map(Vec::from).map_err(|error| {
        if let Some(why) = cause::<NotAwaited>(&error) {
            match why {
                NotAwaited::TooSlow => Problem::with_detail(ProblemKind::Timeout, why.to_string()),
                NotAwaited::PlaceNeeded => Problem::places(&why.to_string()),
            }
        } else if cause::<LengthLimitError>(&error).is_some() {
            Problem::with_detail(
                ProblemKind::PayloadTooLarge,
                format!("the body is larger than {limit} bytes"),
            )
        } else {
            Problem::with_detail(ProblemKind::BadRequest, "the body did not arrive whole")
        }
    })
}

/// The error `E` that ended the reading of a body. Every layer around the body wraps it once more.
fn cause<E: Error + 'static>(error: &axum::Error) -> Option<&E> {
    let mut next: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(error) = next {
        if let Some(found) = error.downcast_ref::<E>() {
            return Some(found);
        }
        next = error.source();
    }
    None
}

/// Parses a writable document.
///
/// # Errors
///
/// 400 for bytes that are not JSON, 422 with every invalid field otherwise.
pub fn parse_document<T: Writable>(bytes: &[u8]) -> Result<T, Problem> {
    parse_writable(bytes).map_err(not_a_document)
}

/// The answer to a body that is no document of its resource.
pub(crate) fn not_a_document(error: BodyError) -> Problem {
    match error {
        BodyError::Malformed(message) => Problem::with_detail(
            ProblemKind::MalformedBody,
            format!("the body is not valid JSON: {message}"),
        ),
        BodyError::Invalid(errors) => Problem::validation(errors),
    }
}

/// The audit actor of a request: the account and the credential it used
/// ([`Authentication::actor`]: `user:<id>/session` or `user:<id>/token:<token id>`), none for an
/// anonymous request.
pub(crate) fn actor_of(parts: &Parts) -> Option<String> {
    Authentication::of(parts).actor()
}

fn with_etag(mut response: Response, stored: &Stored) -> Response {
    if let Ok(value) = HeaderValue::from_str(&etag_header(stored)) {
        let _previous = response.headers_mut().insert(ETAG, value);
    }
    response
}

pub(crate) fn precondition_failed() -> Problem {
    Problem::with_detail(
        ProblemKind::PreconditionFailed,
        "the resource does not match If-Match / If-None-Match; read it again and retry",
    )
}

pub(crate) fn not_found(kind: &str, key: &str) -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        format!("{kind} {key:?} does not exist"),
    )
}

/// A checked document of a `PUT`, ready to be stored.
pub(crate) struct Draft {
    /// The body as it is stored (without a secret).
    pub(crate) canonical: String,
    /// The same as a value, for the diff.
    pub(crate) after: Value,
    /// What happens to the secrets of the resource.
    pub(crate) secrets: Vec<SecretWrite>,
}

/// Parses and checks the document of a `PUT` and encrypts its secrets.
///
/// # Errors
///
/// 400 or 422 for the document, 409 for a secret without a usable key.
pub(crate) fn draft<T: Writable>(
    vault: &Vault,
    kind: &str,
    key: &str,
    bytes: &[u8],
) -> Result<Draft, Problem> {
    let document: T = parse_document(bytes)?;
    Ok(Draft {
        secrets: secret_writes(vault, kind, key, &document)?,
        canonical: canonical(&document),
        after: serde_json::to_value(&document).unwrap_or(Value::Null),
    })
}

/// The answer to a `PUT` and the resource after it, from what the store did.
///
/// # Errors
///
/// 412 for a failed precondition, 409 for sites in the way, the refusal of a stored secret, 500 for a corrupt body.
pub(crate) fn written<T: Writable + ToSchema>(
    vault: &Vault,
    outcome: PutOutcome,
    kind: &str,
    key: &str,
    after: &Value,
    dry_run: bool,
) -> Result<(WriteResult<T>, Stored), Problem> {
    let written = match outcome {
        PutOutcome::Written(written) => written,
        PutOutcome::PreconditionFailed { .. } => return Err(precondition_failed()),
        PutOutcome::SecretRefused(refusal) => return Err(refused(&refusal)),
        PutOutcome::Stranded(found) => return Err(stranded(found)),
        PutOutcome::OwnFactorMissing => {
            return Err(Problem::with_detail(
                ProblemKind::OwnSecondFactorMissing,
                "this would ask a second factor of your own account, which has none: set up an authenticator app or a passkey first; nothing was changed",
            ));
        }
    };
    if written.repaired && !dry_run {
        // The audit row says it too (`repaired`), with who did it.
        tracing::warn!(
            target: "stuffcloud::security",
            kind,
            key,
            "a stored resource had been changed outside the app, and this write replaced it: somebody or something else writes to the database"
        );
    }
    let result = WriteResult {
        result: written.change.into(),
        dry_run,
        diff: changes::<T>(
            written.previous.as_ref(),
            Some((after, written.current.managed)),
        ),
        secrets: written.effects.iter().copied().map(Into::into).collect(),
        lost_logins: written.lost_logins.map(Into::into),
        factor_demand: written.factor_demand.map(Into::into),
        resource: Some(envelope::<T>(
            vault,
            (kind, key),
            &written.current,
            &written.secrets,
        )?),
    };
    Ok((result, written.current))
}

/// The answer to a `DELETE`, from what the store did.
///
/// # Errors
///
/// 404 or 412.
pub(crate) fn deleted<T: Writable + ToSchema>(
    outcome: DeleteOutcome,
    kind: &str,
    key: &str,
    dry_run: bool,
) -> Result<WriteResult<T>, Problem> {
    let (previous, lost_logins) = match outcome {
        DeleteOutcome::Deleted {
            previous,
            lost_logins,
        } => (previous, lost_logins),
        DeleteOutcome::NotFound => return Err(not_found(kind, key)),
        DeleteOutcome::PreconditionFailed { .. } => return Err(precondition_failed()),
    };
    Ok(WriteResult {
        result: WriteChange::Deleted,
        dry_run,
        diff: changes::<T>(Some(&previous), None),
        secrets: cleared_with::<T>(&previous),
        lost_logins: lost_logins.map(Into::into),
        factor_demand: None,
        resource: None,
    })
}

/// `GET` of a resource.
///
/// # Errors
///
/// The problem to answer with (404, 500). Who may read is decided by the route's guard
/// ([`crate::access`]).
pub async fn get<T: Writable + ToSchema + Send + 'static>(
    state: &AppState,
    kind: &'static str,
    key: &'static str,
) -> Result<Response, Problem> {
    let (stored, secrets) = state
        .db(move |db| db.get_with_secrets(kind, key))
        .await?
        .ok_or_else(|| not_found(kind, key))?;
    let document = envelope::<T>(state.vault(), (kind, key), &stored, &secrets)?;
    Ok(with_etag(axum::Json(document).into_response(), &stored))
}

/// `PUT` of a resource (create or replace).
///
/// # Errors
///
/// The problem to answer with (400, 409, 412, 413, 415, 422, 500). Who may write is decided by the
/// route's guard ([`crate::access`]), which runs before the handler.
pub async fn put<T: Writable + ToSchema + Send + 'static>(
    state: &AppState,
    request: Request<Body>,
    kind: &'static str,
    key: &'static str,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let query = resource_query(&parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    // The body may hold a secret: its memory is overwritten as soon as it was read.
    let bytes = Zeroizing::new(read_body(&parts, body).await?);
    let Draft {
        canonical,
        after,
        secrets,
    } = draft::<T>(state.vault(), kind, key, &bytes)?;
    drop(bytes);
    let ctx = WriteContext {
        now: state.now_millis(),
        actor: actor_of(&parts),
        dry_run: query.dry_run,
    };
    let outcome = state
        .db_as(&Authentication::of(&parts), move |db| {
            let document = Document {
                body: &canonical,
                secrets: &secrets,
                managed: query.managed,
            };
            db.put_document(kind, key, &document, &preconditions, &ctx)
        })
        .await?;
    let (result, current) = written::<T>(state.vault(), outcome, kind, key, &after, query.dry_run)?;
    let status = if result.result == WriteChange::Created && !query.dry_run {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok(with_etag(
        (status, axum::Json(result)).into_response(),
        &current,
    ))
}

/// The secrets that go when the resource is deleted; none are named for a body that is no document of
/// `T` ([`parse_stored`]).
fn cleared_with<T: Writable>(previous: &Stored) -> Vec<SecretFieldChange> {
    let Ok(body) = serde_json::from_str::<T>(&previous.body) else {
        return Vec::new();
    };
    T::SECRETS
        .iter()
        .filter(|slot| matches!((slot.get)(&body), Some(SecretField::Stored)))
        .map(|slot| SecretFieldChange::new(slot.field, SecretWriteChange::Cleared))
        .collect()
}

/// `DELETE` of a resource.
///
/// # Errors
///
/// The problem to answer with (400, 404, 412, 500). Who may delete is decided by the route's
/// guard ([`crate::access`]).
pub async fn delete<T: Writable + ToSchema + Send + 'static>(
    state: &AppState,
    parts: &Parts,
    kind: &'static str,
    key: &'static str,
) -> Result<Response, Problem> {
    let query = write_query(parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let ctx = WriteContext {
        now: state.now_millis(),
        actor: actor_of(parts),
        dry_run: query.dry_run,
    };
    let outcome = state
        .db_as(&Authentication::of(parts), move |db| {
            db.delete(kind, key, &preconditions, &ctx)
        })
        .await?;
    let result = deleted::<T>(outcome, kind, key, query.dry_run)?;
    Ok(axum::Json(result).into_response())
}

#[cfg(test)]
mod tests {
    use axum::body::Bytes;
    use http_body_util::{BodyExt as _, Full};
    use serde_json::json;

    use super::*;
    use crate::request_body::Takes;

    fn headers(pairs: &[(&HeaderName, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            let _ = map.append((*name).clone(), HeaderValue::from_str(value).unwrap());
        }
        map
    }

    fn stored(etag: &str, created: i64, updated: i64) -> Stored {
        Stored {
            id: 3,
            body: "{\"names\":[\"intranet\"]}".to_owned(),
            etag: etag.to_owned(),
            created_at: created,
            updated_at: updated,
            managed: false,
        }
    }

    #[test]
    fn timestamps_are_rfc3339() {
        assert_eq!(rfc3339(0).unwrap(), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339(1_763_510_400_123).unwrap(),
            "2025-11-19T00:00:00.123Z"
        );
        assert_eq!(rfc3339(i64::MAX).unwrap_err().kind(), ProblemKind::Internal);
        assert_eq!(rfc3339(i64::MIN).unwrap_err().kind(), ProblemKind::Internal);
    }

    #[test]
    fn meta_of_a_stored_resource() {
        let meta = meta(&Vault::without_key(), &stored("abc", 0, 1000), &[]).unwrap();
        assert_eq!(
            meta,
            ResourceMeta {
                id: 3,
                etag: "\"abc\"".to_owned(),
                created_at: "1970-01-01T00:00:00Z".to_owned(),
                updated_at: "1970-01-01T00:00:01Z".to_owned(),
                secrets: BTreeMap::new(),
                managed: false,
            }
        );
        assert_eq!(
            super::meta(&Vault::without_key(), &stored("abc", 0, i64::MAX), &[])
                .unwrap_err()
                .kind(),
            ProblemKind::Internal
        );
        assert_eq!(
            super::meta(&Vault::without_key(), &stored("abc", i64::MAX, 0), &[])
                .unwrap_err()
                .kind(),
            ProblemKind::Internal
        );
    }

    const NAMES: (&str, &str) = ("settings", "reserved-names");

    fn with_body(body: &str) -> Stored {
        Stored {
            body: body.to_owned(),
            ..stored("abc", 0, 0)
        }
    }

    /// #477: a write that replaces a document from outside names all that is lost, and shows no secret.
    #[test]
    fn what_is_lost_of_a_foreign_document_is_named() {
        use stuffcloud_core::settings::ReservedNames;
        use stuffcloud_core::smtp::Smtp;
        let redacted = json!("[redacted]");
        let list = |body: &str| changes::<ReservedNames>(Some(&with_body(body)), None);
        let entry = |pointer: &str, before: Value| FieldChange {
            pointer: pointer.to_owned(),
            before: Some(before),
            after: None,
        };
        assert_eq!(
            list(r#"{"names":["a"],"more/less":[1],"meta":2}"#),
            [
                entry("/names", json!(["a"])),
                entry("/meta", json!(2)),
                entry("/more~1less", json!([1])),
            ]
        );
        assert_eq!(list(r#"{"names":["a"]}"#), [entry("/names", json!(["a"]))]);
        assert_eq!(list("{}"), []);
        for broken in ["", "{", "[1]", "null"] {
            assert_eq!(list(broken), [entry("", redacted.clone())], "{broken}");
        }
        assert_eq!(changes::<ReservedNames>(None, None), []);

        let mail = |body: &str| changes::<Smtp>(Some(&with_body(body)), None);
        for password in [
            r#""canary""#,
            r#"{"value":"canary"}"#,
            r#"{"ref":"canary"}"#,
            r#"["canary"]"#,
        ] {
            let body = format!(r#"{{"host":"mail.example.org","password":{password},"pass":"x"}}"#);
            assert_eq!(
                mail(&body),
                [
                    entry("/host", json!("mail.example.org")),
                    entry("/password", redacted.clone()),
                    entry("/pass", redacted.clone()),
                ]
            );
        }
        // What the app writes itself is shown as ever.
        for password in [
            json!(null),
            json!({"stored": true}),
            json!({"ref": "STUFFCLOUD_SECRET_SMTP"}),
        ] {
            let body = json!({"password": password}).to_string();
            assert_eq!(mail(&body), [entry("/password", password)]);
        }
    }

    #[test]
    fn envelope_flattens_the_body() {
        use stuffcloud_core::settings::ReservedNames;
        let document =
            envelope::<ReservedNames>(&Vault::without_key(), NAMES, &stored("abc", 0, 0), &[])
                .unwrap();
        assert_eq!(
            serde_json::to_value(&document).unwrap(),
            json!({
                "names": ["intranet"],
                "meta": {"id": 3, "etag": "\"abc\"", "created_at": "1970-01-01T00:00:00Z", "updated_at": "1970-01-01T00:00:00Z"}
            })
        );
        let corrupt = Stored {
            body: "{".to_owned(),
            ..stored("abc", 0, 0)
        };
        assert_eq!(
            envelope::<ReservedNames>(&Vault::without_key(), NAMES, &corrupt, &[])
                .unwrap_err()
                .kind(),
            ProblemKind::UnreadableDocument
        );
        // Before a write such a body counts as none (#395).
        assert_eq!(parse_stored(Some(&corrupt)), None);
        assert_eq!(cleared_with::<ReservedNames>(&corrupt), []);
        assert_eq!(parse_stored(None), None);
        assert_eq!(
            parse_stored(Some(&stored("abc", 0, 0))),
            Some(json!({"names": ["intranet"]}))
        );
    }

    #[test]
    fn diff_lists_changed_fields_only() {
        let fields = ["a", "b", "c"];
        let before = json!({"a": 1, "b": [1], "c": "x"});
        let after = json!({"a": 1, "b": [1, 2], "c": "y"});
        assert_eq!(
            diff(&fields, Some(&before), Some(&after)),
            vec![
                FieldChange {
                    pointer: "/b".to_owned(),
                    before: Some(json!([1])),
                    after: Some(json!([1, 2]))
                },
                FieldChange {
                    pointer: "/c".to_owned(),
                    before: Some(json!("x")),
                    after: Some(json!("y"))
                },
            ]
        );
        assert_eq!(diff(&fields, Some(&before), Some(&before)), Vec::new());
        let created = diff(&["a"], None, Some(&after));
        assert_eq!(
            created,
            vec![FieldChange {
                pointer: "/a".to_owned(),
                before: None,
                after: Some(json!(1))
            }]
        );
        let deleted = diff(&["a"], Some(&before), None);
        assert_eq!(deleted[0].after, None);
        assert_eq!(deleted[0].before, Some(json!(1)));
        assert_eq!(
            serde_json::to_value(&deleted[0]).unwrap(),
            json!({"pointer": "/a", "before": 1})
        );
    }

    #[test]
    fn change_mapping() {
        for (change, expected) in [
            (Change::Created, WriteChange::Created),
            (Change::Updated, WriteChange::Updated),
            (Change::Unchanged, WriteChange::Unchanged),
            (Change::Deleted, WriteChange::Deleted),
        ] {
            assert_eq!(WriteChange::from(change), expected);
            assert_eq!(
                serde_json::to_value(expected).unwrap(),
                json!(change.as_str())
            );
        }
    }

    #[test]
    fn preconditions_from_headers() {
        assert_eq!(
            preconditions(&HeaderMap::new()).unwrap(),
            Preconditions::default()
        );
        let both = preconditions(&headers(&[
            (&IF_MATCH, "\"a\""),
            (&IF_MATCH, "\"b\""),
            (&IF_NONE_MATCH, "*"),
        ]))
        .unwrap();
        assert_eq!(
            both.if_match,
            Some(Condition::parse("\"a\", \"b\"").unwrap())
        );
        assert_eq!(both.if_none_match, Some(Condition::Any));
        let bad = preconditions(&headers(&[(&IF_MATCH, "abc")])).unwrap_err();
        assert_eq!(bad.kind(), ProblemKind::BadRequest);
        assert_eq!(
            bad.body().detail.as_deref(),
            Some("if-match: not a valid entity tag list (at byte 0)")
        );
        let mut binary = HeaderMap::new();
        let _ = binary.insert(IF_NONE_MATCH, HeaderValue::from_bytes(b"\"\xff\"").unwrap());
        let problem = preconditions(&binary).unwrap_err();
        assert_eq!(
            problem.body().detail.as_deref(),
            Some("if-none-match must be visible ASCII")
        );
    }

    #[test]
    fn json_content_types() {
        for good in [
            "application/json",
            "Application/JSON; charset=utf-8",
            "application/merge-patch+json",
            " application/json ",
        ] {
            assert!(
                require_json(&headers(&[(&CONTENT_TYPE, good)])).is_ok(),
                "{good}"
            );
        }
        for bad in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "text/json",
            "application/jsonx",
            "json",
        ] {
            assert_eq!(
                require_json(&headers(&[(&CONTENT_TYPE, bad)]))
                    .unwrap_err()
                    .kind(),
                ProblemKind::UnsupportedMediaType,
                "{bad}"
            );
        }
        assert!(require_json(&HeaderMap::new()).is_err());
    }

    #[test]
    fn query_problems() {
        let (parts, ()) = Request::builder()
            .uri("/x?dryrun=true")
            .body(())
            .unwrap()
            .into_parts();
        let problem = write_query(&parts).unwrap_err();
        assert_eq!(problem.kind(), ProblemKind::BadRequest);
        assert_eq!(
            problem.body().detail.as_deref(),
            Some("unknown query parameter \"dryrun\"")
        );
        let (parts, ()) = Request::builder()
            .uri("/x?dry_run=true")
            .body(())
            .unwrap()
            .into_parts();
        assert!(write_query(&parts).unwrap().dry_run);
    }

    #[tokio::test]
    async fn body_limit() {
        let read = async |text: &'static str| {
            let request = Takes::Json(5).limit(Request::new(Body::from(text)), 100);
            let (parts, body) = request.into_parts();
            read_body(&parts, body).await
        };
        assert_eq!(read("12345").await.unwrap(), b"12345");
        let problem = read("123456").await.unwrap_err();
        assert_eq!(problem.kind(), ProblemKind::PayloadTooLarge);
        assert_eq!(
            problem.body().detail.as_deref(),
            Some("the body is larger than 5 bytes")
        );
    }

    /// A client that hangs up has sent no large body, whatever its error is made of.
    #[tokio::test]
    async fn a_body_that_breaks_off_is_not_too_large() {
        for text in ["", "123", "12345"] {
            let body = Full::new(Bytes::from(text))
                .map_err(|never| match never {})
                .with_trailers(async { Some(Err(std::io::Error::other("connection reset"))) });
            let body = Body::new(body);
            let request = Takes::Json(5).limit(Request::new(body), 100);
            let (parts, body) = request.into_parts();
            let problem = read_body(&parts, body).await.unwrap_err();
            assert_eq!(problem.kind(), ProblemKind::BadRequest, "{text}");
            assert_eq!(
                problem.body().detail.as_deref(),
                Some("the body did not arrive whole")
            );
        }
    }

    #[test]
    fn document_problems() {
        use stuffcloud_core::settings::ReservedNames;
        let malformed = parse_document::<ReservedNames>(b"{").unwrap_err();
        assert_eq!(malformed.kind(), ProblemKind::MalformedBody);
        assert!(
            malformed
                .body()
                .detail
                .unwrap()
                .starts_with("the body is not valid JSON: ")
        );
        let invalid =
            parse_document::<ReservedNames>(br#"{"names":["ok1","X"],"x":1}"#).unwrap_err();
        assert_eq!(invalid.kind(), ProblemKind::ValidationFailed);
        assert_eq!(invalid.body().errors.len(), 2);
    }

    #[test]
    fn etag_header_quotes_the_tag() {
        assert_eq!(etag_header(&stored("abc", 0, 0)), "\"abc\"");
        let response = with_etag(().into_response(), &stored("abc", 0, 0));
        assert_eq!(response.headers()[ETAG], "\"abc\"");
        let response = with_etag(().into_response(), &stored("a\nb", 0, 0));
        assert!(response.headers().get(ETAG).is_none());
    }
}
