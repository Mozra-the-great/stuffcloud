//! Hosted sites as a resource (H-05, SPEC 8 and 10, ADR 0057): `/api/v1/sites/{domain}/{name}` with the actions of a site,
//! `/api/v1/hosting`, and `/api/v1/admin/sites`, which `stuffcloud-app site ...` shares. The versions and files of a site are in
//! [`crate::site_files`].
//!
//! - The key is the domain of the zone and the name. An owner sets one thing as a state, the visibility; what depends on the time
//!   or on what the site is right now (its end, online or not, a new version) is an action.
//! - A site of somebody else is answered like one that does not exist. Only whoever takes a name learns that it is taken.
//! - Every write finds the site by its name, checks whose it is, and then goes by its id: the next site of the name is another one.
//! - Every write needs an account, whatever the zone says (`Requirement::Account`): sites without one have their own routes
//!   ([`crate::anonymous_sites`]).
//! - Taking a site away never needs the right to host, nor the storage.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::request::Parts;
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use stuffcloud_core::field::{FieldError, FieldErrorCode, JsonPointer};
use stuffcloud_core::hosting::{HostingDenial, Visibility};
use stuffcloud_core::lifetime::{LifetimeError, Preset};
use stuffcloud_core::moderation::AppealRequest;
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::settings::BYTES_PER_ENTRY;
use stuffcloud_core::site_request::{
    LifetimeRequest, MIN_SITE_PASSWORD_CHARS, NewSiteRequest, SiteQuery, SiteSpec,
};
use stuffcloud_core::site_state::{Refusal, SiteState, Version};
use stuffcloud_core::site_text::{ReadOnce, SavedText};
use stuffcloud_core::subdomain::{RANDOM_LEN, Subdomain};
use stuffcloud_core::unzip::FREE_BYTES;
use stuffcloud_core::zone::{Domain, ReservedBy};
use stuffcloud_db::{
    Change, Database, DbError, NewSite, Preconditions, Site, SiteCreation, SiteHost, SiteName,
    SiteOwner, SiteStep, SiteTarget, SiteUsage, SiteVersion, Whose, WriteContext, ZONE_KIND,
};
use utoipa::ToSchema;

use crate::accounts::parse_body;
use crate::auth::Authentication;
use crate::content_check::admit_stored;
use crate::hosting::site_limits;
use crate::hosting_loss::HostingLostDocument;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::{
    FieldChange, ResourceMeta, WriteChange, not_found, parse_document, precondition_failed,
    preconditions, read_body, require_json, rfc3339,
};
use crate::state::AppState;
use crate::token_api::{run, with_etag, write, write_context, written_response};

/// What an account can host, below `/api/v1`.
pub const HOSTING_PATH: &str = "/hosting";
/// The own sites below `/api/v1`.
pub const SITES_PATH: &str = "/sites";
/// One of them below `/api/v1`.
pub const SITE_PATH: &str = "/sites/{domain}/{name}";
/// Its end below `/api/v1`.
pub const SITE_LIFETIME_PATH: &str = "/sites/{domain}/{name}/lifetime";
/// Takes it offline; below `/api/v1`.
pub const SITE_APPEAL_PATH: &str = "/sites/{domain}/{name}/appeal";
/// Takes it offline; below `/api/v1`.
pub const SITE_TAKE_DOWN_PATH: &str = "/sites/{domain}/{name}/take-down";
/// Puts it online again; below `/api/v1`.
pub const SITE_PUT_UP_PATH: &str = "/sites/{domain}/{name}/put-up";
/// Everybody's sites below `/api/v1`.
pub const ADMIN_SITES_PATH: &str = "/admin/sites";
/// One of them below `/api/v1`.
pub const ADMIN_SITE_PATH: &str = "/admin/sites/{id}";
/// Takes one of them offline; below `/api/v1`.
pub const ADMIN_SITE_TAKE_DOWN_PATH: &str = "/admin/sites/{id}/take-down";

/// How many names are drawn for a site without a chosen one. With 10 random bytes each the first one is free, unless the
/// admin has reserved it.
const DRAWS: usize = 16;

/// What an answer calls a site.
pub(crate) const SITE: &str = "site";

/// The key in the path of a site.
#[derive(Debug, Clone, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub struct SiteKeyPath {
    /// The domain of the zone in lower case.
    #[param(example = "example.org")]
    pub domain: String,
    /// The name of the site in lower case.
    #[param(example = "garden")]
    pub name: String,
}

impl SiteKeyPath {
    pub(crate) fn text(&self) -> String {
        format!("{}/{}", self.domain, self.name)
    }

    /// 404: there is no such site, or it is somebody else's.
    pub(crate) fn unknown(&self) -> Problem {
        not_found(SITE, &self.text())
    }
}

/// What files use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct UsageDocument {
    /// The bytes of all files.
    pub bytes: u64,
    /// How many files there are.
    pub files: u64,
    /// How many directories they lie in.
    pub folders: u64,
}

impl From<SiteUsage> for UsageDocument {
    fn from(usage: SiteUsage) -> Self {
        Self {
            bytes: usage.bytes,
            files: usage.files,
            folders: usage.folders,
        }
    }
}

/// How far a new version is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum VersionState {
    /// Files can be sent.
    Draft,
    /// An archive is being unpacked into it. It is there as a whole or not at all; until then no other file can be sent, and it cannot be
    /// published. Dropping it stops that.
    Receiving,
    /// It is being published. When the storage fails the server repeats that until it is done.
    Publishing,
}

/// The version of a site that is on its way in. A site has one at most.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct VersionDocument {
    /// Its id.
    #[schema(example = "9f86d081884c7d659a2feaa0c55ad015")]
    pub id: String,
    /// How far it is.
    pub state: VersionState,
    /// What its files use, with those that are being sent.
    pub usage: UsageDocument,
    /// When it was started (RFC 3339, UTC).
    pub created_at: String,
    /// Its last change (RFC 3339, UTC). Seven days after it an untouched version is dropped. Until then it counts for
    /// the storage of the account.
    pub updated_at: String,
}

impl VersionDocument {
    fn new(version: &SiteVersion) -> Result<Self, Problem> {
        Ok(Self {
            id: version.draft.clone(),
            state: match version.stage {
                Version::Draft => VersionState::Draft,
                Version::Filling => VersionState::Receiving,
                Version::Publishing { .. } => VersionState::Publishing,
            },
            usage: version.usage.into(),
            created_at: rfc3339(version.created_at)?,
            updated_at: rfc3339(version.updated_at)?,
        })
    }
}

/// Who gets to see a site. An admin sees what is needed to run the instance, and nothing that somebody wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum View<'a> {
    /// Its owner.
    Own,
    /// An admin or the operator, with the login name of the owner.
    Admin(Option<&'a str>),
}

/// What a site says of its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SiteTextFacts {
    /// Its title; it can be empty. Absent for admins, as it is content.
    #[schema(example = "Tomatoes in May")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// How many files it has.
    pub files: usize,
    /// Whether it can be read once. Then it is on no address but the first page of the site, and gone for good after somebody read it there.
    pub once: bool,
    /// The `ETag` of the text, not that of the site. Absent for admins: whoever guesses a text could check it with this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// Whether its page shows pictures from other servers now, which learn the network address of every reader.
    pub pictures_shown: bool,
    /// When the server tried in vain to write the page again after an update (RFC 3339, UTC); for a moment also while it tries. The page is still
    /// the old one, and the server tries again a day later. Absent: nothing failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rewrite_failed_at: Option<String>,
    /// Since when there is an edit link (RFC 3339, UTC): whoever has it can change the title and the files. Absent: there is none,
    /// and only the owner of the site changes the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_link_since: Option<String>,
    /// When somebody read it (RFC 3339, UTC); its content is gone since then. Nobody is told who. Absent: nobody has, or everybody can. Up to
    /// five seconds late, and as late as it is stopped while the server is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// How it stands with the reading, for a text that can be read once. Absent for one that everybody can read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_state: Option<ReadState>,
}

/// How a text that can be read once stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadState {
    /// Nobody has read it.
    Unread,
    /// Somebody has, at `read_at`. Its content is gone.
    Read,
    /// Nobody knows whether somebody has, and the operator let it count as read. Its content is gone since `read_at`.
    PresumedRead,
    /// Nobody knows whether somebody has, because the server may have been put back to an older state. Visitors do not get it until the operator says
    /// what it is; its owner still has the content.
    Unknown,
}

/// When a text was read that can be read once (RFC 3339, UTC), and how it stands.
pub(crate) fn read_of(text: &SavedText) -> Result<(Option<String>, Option<ReadState>), Problem> {
    Ok(match text.once {
        None => (None, None),
        Some(ReadOnce::Unread(_)) => (None, Some(ReadState::Unread)),
        Some(ReadOnce::Unknown(_)) => (None, Some(ReadState::Unknown)),
        Some(ReadOnce::Read { at, presumed }) => {
            let state = if presumed {
                ReadState::PresumedRead
            } else {
                ReadState::Read
            };
            (Some(rfc3339(at)?), Some(state))
        }
    })
}

impl SiteTextFacts {
    fn new(text: &SavedText, edit_link_at: Option<i64>, view: View<'_>) -> Result<Self, Problem> {
        let own = view == View::Own;
        let (read_at, read_state) = read_of(text)?;
        Ok(Self {
            title: own.then(|| text.record.title.clone()),
            files: text.record.files.len(),
            once: text.once.is_some(),
            etag: own.then(|| format!("\"{}\"", text.record.etag)),
            pictures_shown: text.shows_pictures,
            rewrite_failed_at: text.rewrite_failed_at.map(rfc3339).transpose()?,
            edit_link_since: edit_link_at.map(rfc3339).transpose()?,
            read_at,
            read_state,
        })
    }
}

/// The read-only facts of a site.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SiteMeta {
    /// The domain of its zone.
    #[schema(example = "example.org")]
    pub zone: String,
    /// Its name.
    #[schema(example = "garden")]
    pub name: String,
    /// Where it is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// Whether the owner chose the name; the server drew every other one.
    pub name_chosen: bool,
    /// The login name of the owner. Only in the answers for admins, and absent for a site of nobody.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "alice")]
    pub owner: Option<String>,
    /// `draft`: never published. `published`: online, unless its zone is switched off, its account disabled or
    /// `hosting_lost` over, or `blocked_since` is there. `expired`: its
    /// end has come; a new end brings it back until it is deleted. `unpublished`: somebody took it offline.
    pub state: SiteState,
    /// When its time is over (RFC 3339, UTC); absent for one that is permanent, and for one that was never published.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// The owner may not host the site where it is any more, so it goes offline after seven days, or is by now. Absent: the owner may.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hosting_lost: Option<HostingLostDocument>,
    /// A moderator took the site down at this time (RFC 3339, UTC): it is offline, whatever its state is, until a moderator ends that. Absent: nobody did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_since: Option<String>,
    /// What a moderator wrote to the owner about that. Absent: nothing, or it is not blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(example = "This page asks for passwords of another service.")]
    pub blocked_message: Option<String>,
    /// When its owner sent an appeal against the block (`POST /api/v1/sites/{domain}/{name}/appeal`). Absent: not yet, or it is not blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub appealed_at: Option<String>,
    /// What the published version uses.
    pub usage: UsageDocument,
    /// Whether visitors have to give a password. Nobody is shown which.
    pub has_password: bool,
    /// The published version is a text (`GET .../text`); absent: it is not, or there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<SiteTextFacts>,
    /// The new version, if there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<VersionDocument>,
    /// What every resource has.
    #[serde(flatten)]
    pub resource: ResourceMeta,
}

/// A site as `GET` returns it: the writable shape plus `meta`.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SiteDocument {
    /// What its owner sets.
    #[serde(flatten)]
    pub site: SiteSpec,
    /// Read-only facts; ignored when the document is sent back with `PUT`.
    pub meta: SiteMeta,
}

impl SiteDocument {
    pub(crate) fn new(site: &Site, view: View<'_>) -> Result<Self, Problem> {
        Ok(Self {
            site: SiteSpec {
                visibility: site.visibility,
            },
            meta: SiteMeta {
                zone: site.zone.clone(),
                name: site.name.clone(),
                address: site.address.clone(),
                name_chosen: site.chosen,
                owner: match view {
                    View::Own => None,
                    View::Admin(owner) => owner.map(str::to_owned),
                },
                state: site.state,
                expires_at: site.expires_at.map(rfc3339).transpose()?,
                hosting_lost: site
                    .hosting_lost
                    .map(HostingLostDocument::new)
                    .transpose()?,
                blocked_since: site
                    .blocked
                    .as_ref()
                    .map(|blocked| rfc3339(blocked.at))
                    .transpose()?,
                blocked_message: site.blocked_message().map(str::to_owned),
                appealed_at: site.appeal().map(|appeal| rfc3339(appeal.at)).transpose()?,
                usage: site.usage.into(),
                has_password: site.password.is_some(),
                text: site
                    .text
                    .as_ref()
                    .map(|text| SiteTextFacts::new(text, site.edit_link_at, view))
                    .transpose()?,
                version: site
                    .version
                    .as_ref()
                    .map(VersionDocument::new)
                    .transpose()?,
                resource: ResourceMeta {
                    id: site.id,
                    etag: format!("\"{}\"", site.etag()),
                    created_at: rfc3339(site.created_at)?,
                    updated_at: rfc3339(site.updated_at)?,
                    secrets: std::collections::BTreeMap::new(),
                    managed: false,
                },
            },
        })
    }
}

/// A page of sites.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SiteList {
    /// The sites, the oldest first.
    pub sites: Vec<SiteDocument>,
    /// The `after` of the next page; absent on the last one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    /// The ids of sites on this page that cannot be read, because their row was changed outside the app or by a newer version of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<i64>,
}

/// The answer to a write of a site.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct SiteWritten {
    /// What happened.
    pub result: WriteChange,
    /// Whether this was a dry run (then nothing was changed).
    pub dry_run: bool,
    /// What changed (or would change) of the visibility, the state, the end, the new version, whether there is a password, and the text.
    pub diff: Vec<FieldChange>,
    /// After a deletion: until when only its owner can take the name again (RFC 3339, UTC), or nobody when the site was blocked. Absent
    /// when everybody can as soon as the files are gone. After every deletion a moderator can decide that nobody gets the name for a while,
    /// and the answer does not say so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_held_until: Option<String>,
    /// The site after the write; absent after a deletion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<SiteDocument>,
}

/// The fields that a write of a site can change.
const COMPARED: [&str; 6] = [
    "/visibility",
    "/meta/state",
    "/meta/expires_at",
    "/meta/version/id",
    "/meta/has_password",
    "/meta/text",
];

/// What a write changed.
fn difference(before: Option<&SiteDocument>, after: Option<&SiteDocument>) -> Vec<FieldChange> {
    let value = |document: Option<&SiteDocument>| {
        document.and_then(|document| serde_json::to_value(document).ok())
    };
    let (before, after) = (value(before), value(after));
    COMPARED
        .into_iter()
        .filter_map(|pointer| {
            let of =
                |document: &Option<serde_json::Value>| document.as_ref()?.pointer(pointer).cloned();
            let (before, after) = (of(&before), of(&after));
            (before != after).then(|| FieldChange {
                pointer: pointer.to_owned(),
                before,
                after,
            })
        })
        .collect()
}

/// The account that sent a request, as the database wants it.
#[derive(Debug, Clone)]
pub(crate) struct Host {
    user_id: i64,
    /// Those of the token; `None` for a session.
    scopes: Option<Scopes>,
}

impl Host {
    /// The guard lets only requests with an account in.
    pub(crate) fn of(parts: &Parts) -> Result<Self, Problem> {
        match Authentication::of(parts) {
            // The guard keeps an edit link and the key of a site from every route that asks for this.
            Authentication::Anonymous
            | Authentication::EditLink(_)
            | Authentication::SiteKey(_) => Err(Problem::with_detail(
                ProblemKind::Unauthenticated,
                "this needs a login or an API token",
            )),
            Authentication::Session(session) => Ok(Self {
                user_id: session.user.id,
                scopes: None,
            }),
            Authentication::Token(caller) => Ok(Self {
                user_id: caller.owner.id,
                scopes: Some(caller.scopes),
            }),
        }
    }

    pub(crate) const fn user_id(&self) -> i64 {
        self.user_id
    }

    pub(crate) const fn owner(&self) -> SiteOwner<'_> {
        let user_id = self.user_id;
        match &self.scopes {
            None => SiteOwner::Session { user_id },
            Some(scopes) => SiteOwner::Token { user_id, scopes },
        }
    }

    pub(crate) const fn whose(&self) -> Whose {
        Whose::Account(self.user_id)
    }
}

/// 403 for a site that the caller may not have in its zone.
pub(crate) fn denied(denial: HostingDenial) -> Problem {
    let detail = match denial {
        HostingDenial::Unauthorized(_) => "the account or token may not host sites",
        HostingDenial::ZoneDisabled => "the zone is switched off",
        HostingDenial::AnonymousNotAllowed | HostingDenial::AnonymousPublic => {
            "the zone takes no such site without an account"
        }
        HostingDenial::NotAllowedHere => "this account may not host in this zone",
        HostingDenial::PublicNotAllowed => "the zone allows no public sites",
    };
    Problem::with_detail(ProblemKind::Forbidden, detail)
}

/// 422 for a lifetime that the site cannot have.
fn no_lifetime(error: LifetimeError) -> Problem {
    Problem::validation(vec![FieldError::new(
        JsonPointer::root().key("lifetime"),
        FieldErrorCode::InvalidValue,
        error.to_string(),
    )])
}

/// The site after a step, or why there was none. `unknown` is the answer when it does not exist.
pub(crate) fn stepped(
    step: SiteStep,
    unknown: impl FnOnce() -> Problem,
) -> Result<(Change, Site), Problem> {
    match step {
        SiteStep::Done(change, site) => Ok((change, *site)),
        SiteStep::NotFound => Err(unknown()),
        SiteStep::PreconditionFailed => Err(precondition_failed()),
        SiteStep::Denied(denial) => Err(denied(denial)),
        SiteStep::Lifetime(error) => Err(no_lifetime(error)),
        SiteStep::Refused(Refusal::NoVersion) => Err(Problem::with_detail(
            ProblemKind::NotFound,
            "the site has no such version",
        )),
        SiteStep::Refused(refusal) => Err(Problem::with_detail(
            ProblemKind::Conflict,
            refusal.to_string(),
        )),
    }
}

/// The answer to a write that turned `before` into `after`.
pub(crate) fn written(
    change: WriteChange,
    before: Option<&Site>,
    after: Option<&Site>,
    view: View<'_>,
    ctx: &WriteContext,
) -> Result<SiteWritten, Problem> {
    let document = |site: Option<&Site>| site.map(|site| SiteDocument::new(site, view)).transpose();
    let resource = document(after)?;
    let held = match (before, after) {
        (Some(site), None) => site.name_hold(ctx.now),
        _ => None,
    };
    Ok(SiteWritten {
        result: change,
        dry_run: ctx.dry_run,
        diff: difference(document(before)?.as_ref(), resource.as_ref()),
        name_held_until: held.map(rfc3339).transpose()?,
        resource,
    })
}

#[expect(clippy::needless_pass_by_value, reason = "it is what map_err calls")]
pub(crate) fn failed(error: DbError) -> Problem {
    Problem::database(&error)
}

/// The site with this key if it is one of `whose`.
pub(crate) fn find(db: &Database, key: &SiteKeyPath, whose: Whose) -> Result<Site, Problem> {
    let (Ok(zone), Ok(name)) = (Domain::parse(&key.domain), Subdomain::parse(&key.name)) else {
        return Err(key.unknown());
    };
    db.site(&zone, &name, whose)
        .map_err(failed)?
        .ok_or_else(|| key.unknown())
}

/// A page of the sites of `whose`; `with_owners` names the owner of each.
///
/// # Errors
///
/// 500.
pub(crate) fn list(
    db: &Database,
    whose: Whose,
    query: &SiteQuery,
    with_owners: bool,
) -> Result<SiteList, Problem> {
    let page = db.sites_page(whose, query).map_err(failed)?;
    Ok(SiteList {
        sites: page
            .sites
            .into_iter()
            .map(|(site, owner)| {
                let view = if with_owners {
                    View::Admin(owner.as_deref())
                } else {
                    View::Own
                };
                SiteDocument::new(&site, view)
            })
            .collect::<Result<_, _>>()?,
        next: page.next,
        unreadable: page.unreadable,
    })
}

/// What the operator does with the site `id` of anybody.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdminStep {
    TakeDown,
    Delete,
}

/// The site `id` with the login name of its owner; `None`: it is there, and its row cannot be read.
pub(crate) fn anybodys(db: &Database, id: i64) -> Result<Option<(Site, Option<String>)>, Problem> {
    let query = SiteQuery {
        after: id.saturating_sub(1),
        limit: 1,
        hosting: None,
    };
    let page = db.sites_page(Whose::Everybody, &query).map_err(failed)?;
    if page.unreadable.contains(&id) {
        return Ok(None);
    }
    page.sites
        .into_iter()
        .find(|(site, _owner)| site.id == id)
        .map(Some)
        .ok_or_else(|| not_found(SITE, &id.to_string()))
}

/// The answer about a site whose row cannot be read, where that is needed.
fn unreadable() -> Problem {
    Problem::with_detail(
        ProblemKind::UnreadableDocument,
        "what the database has of this site cannot be read, so it is not served and nobody can change it. An admin can delete it",
    )
}

/// One site of anybody.
///
/// # Errors
///
/// 404, 500 (also when the row cannot be read).
pub(crate) fn admin_read(db: &Database, id: i64) -> Result<SiteDocument, Problem> {
    let (site, owner) = anybodys(db, id)?.ok_or_else(unreadable)?;
    SiteDocument::new(&site, View::Admin(owner.as_deref()))
}

/// Changes a site of anybody that can be read, on the host.
///
/// # Errors
///
/// 404, 500, and those of the step.
pub(crate) fn change_anybodys(
    db: &Database,
    id: i64,
    ctx: &WriteContext,
    work: impl FnOnce(SiteTarget<'_>) -> Result<SiteStep, DbError>,
) -> Result<SiteWritten, Problem> {
    let (before, owner) = anybodys(db, id)?.ok_or_else(unreadable)?;
    let step = work(id.into()).map_err(failed)?;
    let (change, site) = stepped(step, || not_found(SITE, &id.to_string()))?;
    written(
        change.into(),
        Some(&before),
        Some(&site),
        View::Admin(owner.as_deref()),
        ctx,
    )
}

/// Takes a site of anybody offline, or deletes it. One whose row cannot be read can only be deleted, and the answer does not
/// say what was lost.
///
/// # Errors
///
/// 404, 409, 412, 500.
pub(crate) fn admin_step(
    db: &Database,
    id: i64,
    step: AdminStep,
    preconditions: &Preconditions,
    ctx: &WriteContext,
) -> Result<SiteWritten, Problem> {
    let target = SiteTarget {
        id,
        preconditions: Some(preconditions),
    };
    let unknown = || not_found(SITE, &id.to_string());
    let Some((before, owner)) = anybodys(db, id)? else {
        if step == AdminStep::TakeDown {
            return Err(unreadable());
        }
        let done = db.delete_unreadable_site(target, ctx).map_err(failed)?;
        let (change, site) = stepped(done, unknown)?;
        let held = site.name_hold(ctx.now).map(rfc3339).transpose()?;
        return Ok(SiteWritten {
            name_held_until: held,
            ..written(change.into(), None, None, View::Admin(None), ctx)?
        });
    };
    let (done, after) = match step {
        AdminStep::TakeDown => (db.take_site_down(target, Whose::Everybody, ctx), true),
        AdminStep::Delete => (db.delete_site(target, Whose::Everybody, ctx), false),
    };
    let (change, site) = stepped(done.map_err(failed)?, unknown)?;
    written(
        change.into(),
        Some(&before),
        after.then_some(&site),
        View::Admin(owner.as_deref()),
        ctx,
    )
}

pub(crate) fn response(written: SiteWritten) -> Response {
    let etag = written
        .resource
        .as_ref()
        .map(|site| site.meta.resource.etag.clone());
    written_response(written.result, written.dry_run, etag, written)
}

/// A site that somebody wants to have.
struct Wanted {
    zone: Domain,
    /// `None`: one of the draws.
    name: Option<Subdomain>,
    draws: Vec<[u8; RANDOM_LEN]>,
    visibility: Visibility,
    app_host: String,
}

fn create(
    db: &Database,
    wanted: &Wanted,
    host: &Host,
    ctx: &WriteContext,
) -> Result<SiteWritten, Problem> {
    let name = wanted
        .name
        .as_ref()
        .map_or(SiteName::Random(&wanted.draws), SiteName::Chosen);
    let site = NewSite {
        zone: &wanted.zone,
        name,
        visibility: wanted.visibility,
        app_host: &wanted.app_host,
    };
    let created = db
        .create_site(&site, &SiteHost::from(host.owner()), ctx)
        .map_err(failed)?;
    let refusal = |kind, detail: &str| Err(Problem::with_detail(kind, detail));
    match created {
        SiteCreation::Created { site, .. } => {
            written(WriteChange::Created, None, Some(&site), View::Own, ctx)
        }
        SiteCreation::UnknownZone => Err(not_found(ZONE_KIND, wanted.zone.as_str())),
        SiteCreation::Refused(denial) => Err(denied(denial)),
        SiteCreation::ChoiceNeedsAccount => {
            refusal(ProblemKind::Unauthenticated, "a site needs an account")
        }
        SiteCreation::NameReserved(by) => refusal(
            ProblemKind::NameReserved,
            match by {
                ReservedBy::Instance => "nobody can have this name on this instance",
                ReservedBy::Zone => "nobody can have this name in this zone",
                ReservedBy::Derived => "the app or another zone lives at this name",
            },
        ),
        SiteCreation::NameTaken => refusal(
            ProblemKind::NameTaken,
            "another site has this name, or had it until a short time ago",
        ),
        SiteCreation::TooManySites(most) => Err(Problem::with_detail(
            ProblemKind::LimitReached,
            format!(
                "this account can have {most} sites, with the names that are still held for it"
            ),
        )),
        // About sites without an account, which this does not make.
        SiteCreation::TooManyAnonymous(most) => Err(too_many_anonymous(most)),
        SiteCreation::NoFreeDraw => Err(Problem::internal(&"none of the drawn names was free")),
    }
}

/// 409: as many sites without an account are there as there may be.
pub(crate) fn too_many_anonymous(most: u32) -> Problem {
    Problem::with_detail(
        ProblemKind::LimitReached,
        format!(
            "{most} sites on this server were made without an account, and there can be no more of them at the moment. Try again when some are over, or log in"
        ),
    )
}

/// The random bytes for the names that the database tries for a new site.
pub(crate) fn draws() -> Result<Vec<[u8; RANDOM_LEN]>, Problem> {
    let mut draws = vec![[0; RANDOM_LEN]; DRAWS];
    for draw in &mut draws {
        getrandom::fill(draw).map_err(|error| Problem::internal(&error))?;
    }
    Ok(draws)
}

/// What stops a new site before anybody looks at its name: hosting is off, or the account makes too many.
fn admit_creation(state: &AppState, host: &Host, now: i64) -> Result<(), Problem> {
    let _files = state.hosting().files()?;
    state.hosting().admit_creation(host.user_id(), now)
}

pub(crate) fn app_host(state: &AppState) -> String {
    state.auth().app_origin.host().to_owned()
}

/// `GET /api/v1/hosting`: what an account can do here.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct HostingDocument {
    /// Whether this instance hosts sites. `false`: every write that needs their files is refused.
    pub enabled: bool,
    /// Whether a site can have a password (`PUT /api/v1/sites/{domain}/{name}/password`).
    pub site_passwords: bool,
    /// The shortest one, in characters.
    pub site_password_min_length: usize,
    /// Whether a text can be one that is read once (`once` in `PUT /api/v1/sites/{domain}/{name}/text`).
    pub texts_read_once: bool,
    /// The zones in which the caller may make sites.
    pub zones: Vec<HostingZoneDocument>,
    /// The lifetime of a site for which none is chosen.
    pub default_lifetime: Preset,
    /// The latest end that can be chosen as a time, in days from now.
    pub max_days: u32,
    /// How many days a site is kept after its end.
    pub grace_days: u32,
    /// What one version of a site can have at most.
    pub site_limits: UsageDocument,
    /// What a new text can be.
    pub texts: TextLimitsDocument,
    /// What a new version from an archive can take (`POST /api/v1/sites/{domain}/{name}/archive`).
    pub archives: ArchiveLimitsDocument,
    /// The bytes that all sites of the account can take together, with the versions that are not published yet. Each file and each
    /// directory counts `entry_bytes` on top of its content.
    pub storage_bytes: u64,
    /// How many of them they take now.
    pub storage_used_bytes: u64,
    /// What a file or a directory counts on top of its content, also an empty one.
    pub entry_bytes: u64,
}

/// What a text can be that is stored now (`PUT /api/v1/sites/{domain}/{name}/text`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct TextLimitsDocument {
    /// How many files it can have.
    #[schema(example = 50)]
    pub files: u32,
    /// The bytes of one file.
    #[schema(example = 1_000_000)]
    pub file_bytes: u64,
    /// The bytes of all its files together.
    #[schema(example = 2_000_000)]
    pub bytes: u64,
    /// Whether the admin allows a text to show its pictures. Each has a switch of its own (`pictures`).
    pub pictures: bool,
}

/// What an archive may take that is sent now (`POST /api/v1/sites/{domain}/{name}/archive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct ArchiveLimitsDocument {
    /// How many times its own size may come out of it, after the first `free_bytes`.
    #[schema(example = 100)]
    pub ratio: u32,
    /// So many bytes may come out of every archive, however small it is.
    #[schema(example = 16_000_000)]
    pub free_bytes: u64,
    /// How many the account can have unpacked at once.
    #[schema(example = 1)]
    pub at_once: u32,
}

/// A zone in which the caller may make sites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct HostingZoneDocument {
    /// The domain of the zone.
    #[schema(example = "example.org")]
    pub domain: String,
    /// What the names of its sites are directly below.
    #[schema(example = "example.org")]
    pub site_base: String,
    /// Whether they may be public.
    pub public_sites: bool,
}

/// `GET /api/v1/hosting`.
#[utoipa::path(
    get,
    path = "/api/v1/hosting",
    tag = "sites",
    operation_id = "getHosting",
    responses(
        (status = 200, description = "Where the caller may host, how long sites live and what they may use", body = HostingDocument),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_hosting(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    let enabled = state.hosting().is_configured();
    let site_passwords = state.site_routes().can_protect();
    let texts_read_once = state.site_routes().can_read_once();
    let host = match Host::of(&parts) {
        Ok(host) => host,
        Err(problem) => return problem.into_response(),
    };
    let read = state
        .db(move |db| {
            let options = db.hosting_options(&host.owner())?;
            Ok((options, db.hosting_usage(host.user_id())?))
        })
        .await;
    match read {
        Ok((options, used)) => {
            state
                .hosting()
                .note_unreadable_zones(&options.unreadable_zones);
            let limits = site_limits(&options.quotas);
            axum::Json(HostingDocument {
                enabled,
                site_passwords,
                site_password_min_length: MIN_SITE_PASSWORD_CHARS,
                texts_read_once,
                zones: options
                    .zones
                    .into_iter()
                    .map(|zone| HostingZoneDocument {
                        domain: zone.zone.domain.to_string(),
                        site_base: zone.zone.site_base(),
                        public_sites: zone.public,
                    })
                    .collect(),
                default_lifetime: options.lifetimes.default_lifetime,
                max_days: options.lifetimes.max_days,
                grace_days: options.lifetimes.grace_days,
                site_limits: UsageDocument {
                    bytes: limits.bytes,
                    files: limits.files,
                    folders: limits.folders,
                },
                texts: TextLimitsDocument {
                    files: options.texts.max_files,
                    file_bytes: options.texts.file_bytes(),
                    bytes: options.texts.text_bytes(),
                    pictures: options.texts.pictures,
                },
                archives: ArchiveLimitsDocument {
                    ratio: options.archives.ratio,
                    free_bytes: FREE_BYTES,
                    at_once: options.archives.at_once_per_account,
                },
                storage_bytes: options.quotas.storage_bytes(),
                storage_used_bytes: used.usage.storage(),
                entry_bytes: BYTES_PER_ENTRY,
            })
            .into_response()
        }
        Err(problem) => problem.into_response(),
    }
}

async fn list_inner(state: &AppState, parts: &Parts, everybody: bool) -> Result<Response, Problem> {
    let query = SiteQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    let whose = if everybody {
        Whose::Everybody
    } else {
        Host::of(parts)?.whose()
    };
    let page = run(state, move |db| list(db, whose, &query, everybody)).await?;
    Ok(axum::Json(page).into_response())
}

/// `GET /api/v1/sites`.
#[utoipa::path(
    get,
    path = "/api/v1/sites",
    tag = "sites",
    operation_id = "listSites",
    params(
        ("after" = Option<i64>, Query, description = "Continue after the site with this id (`next` of the page before)"),
        ("limit" = Option<u16>, Query, description = "Sites per page, 1 to 200; default 50"),
        ("hosting" = Option<String>, Query, description = "`lost`: only sites whose owner may not host them where they are any more (`meta.hosting_lost`). `allowed`: only the others"),
    ),
    responses(
        (status = 200, description = "A page of the caller's sites, the oldest first", body = SiteList),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_sites(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    list_inner(&state, &parts, false)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

async fn create_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let host = Host::of(&parts)?;
    state
        .hosting()
        .admit_write(host.user_id(), state.now_millis())?;
    let ctx = write_context(state, &parts)?;
    let request: NewSiteRequest = parse_body(&parts, body).await?;
    let zone = Domain::parse(&request.zone).map_err(|error| Problem::internal(&error))?;
    admit_creation(state, &host, ctx.now)?;
    let wanted = Wanted {
        zone,
        name: None,
        draws: draws()?,
        visibility: request.visibility,
        app_host: app_host(state),
    };
    let written = write(state, &parts, move |db| create(db, &wanted, &host, &ctx)).await?;
    Ok(response(written))
}

/// `POST /api/v1/sites`.
#[utoipa::path(
    post,
    path = "/api/v1/sites",
    tag = "sites",
    operation_id = "createSite",
    params(
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing. The name in the answer is an example"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = NewSiteRequest, description = "Zone and visibility; the server draws the name. For a chosen name use PUT /api/v1/sites/{domain}/{name}"),
    responses(
        (status = 200, description = "A dry run", body = SiteWritten),
        (status = 201, description = "Created: a site without files, which is not online yet", body = SiteWritten),
        (status = 400, description = "Malformed body or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host such a site there, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The account has all the sites it can have (limit-reached), or this instance hosts none (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many new sites or too many changes in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn create_site(State(state): State<AppState>, request: Request<Body>) -> Response {
    create_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/sites/{domain}/{name}`.
#[utoipa::path(
    get,
    path = "/api/v1/sites/{domain}/{name}",
    tag = "sites",
    operation_id = "getSite",
    params(SiteKeyPath),
    responses(
        (status = 200, description = "The site", body = SiteDocument),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_site(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let read = match Host::of(&parts) {
        Ok(host) => {
            run(&state, move |db| {
                SiteDocument::new(&find(db, &key, host.whose())?, View::Own)
            })
            .await
        }
        Err(problem) => Err(problem),
    };
    match read {
        Ok(site) => {
            let etag = site.meta.resource.etag.clone();
            with_etag(StatusCode::OK, site, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

async fn put_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    let host = Host::of(&parts)?;
    state
        .hosting()
        .admit_write(host.user_id(), state.now_millis())?;
    let ctx = write_context(state, &parts)?;
    let preconditions = preconditions(&parts.headers)?;
    require_json(&parts.headers)?;
    let bytes = read_body(&parts, body).await?;
    let spec: SiteSpec = parse_document(&bytes)?;
    let unusable = |error: String| {
        Problem::with_detail(
            ProblemKind::BadRequest,
            format!("{:?} cannot be the key of a site: {error}", key.text()),
        )
    };
    let wanted = Wanted {
        zone: Domain::parse(&key.domain).map_err(|error| unusable(error.to_string()))?,
        name: Some(Subdomain::parse(&key.name).map_err(|error| unusable(error.to_string()))?),
        draws: Vec::new(),
        visibility: spec.visibility,
        app_host: app_host(state),
    };
    let in_job = state.clone();
    let written = write(state, &parts, move |db| {
        let before = match find(db, &key, host.whose()) {
            Ok(site) => site,
            Err(problem) if problem.kind() == ProblemKind::NotFound => {
                if !preconditions.allow(None) {
                    return Err(precondition_failed());
                }
                admit_creation(&in_job, &host, ctx.now)?;
                return create(db, &wanted, &host, &ctx);
            }
            Err(problem) => return Err(problem),
        };
        let target = SiteTarget {
            id: before.id,
            preconditions: Some(&preconditions),
        };
        let step = db
            .change_visibility(target, &host.owner(), spec.visibility, &ctx)
            .map_err(failed)?;
        let (change, site) = stepped(step, || key.unknown())?;
        written(change.into(), Some(&before), Some(&site), View::Own, &ctx)
    })
    .await?;
    Ok(response(written))
}

/// `PUT /api/v1/sites/{domain}/{name}`.
#[utoipa::path(
    put,
    path = "/api/v1/sites/{domain}/{name}",
    tag = "sites",
    operation_id = "putSite",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Validate and report the diff, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "`*`: create only"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = SiteSpec, description = "The full writable shape; a `meta` member is ignored"),
    responses(
        (status = 200, description = "Updated or unchanged (or a dry run)", body = SiteWritten),
        (status = 201, description = "Created: a site without files, which is not online yet", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query, or no site can have this key", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host such a site there, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such zone", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The name is taken (name-taken) or nobody can have it (name-reserved), the account has all the sites it can have (limit-reached), or this instance hosts none (hosting-not-configured)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "Invalid fields", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many new sites or too many changes in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
        (status = 503, description = "The storage of the sites cannot be used (only for a new site)", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_site(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    put_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// Counts a change that has a pace ([`crate::hosting::WRITE_PACE`]).
pub(crate) fn admit_change(state: &AppState, parts: &Parts) -> Result<(), Problem> {
    state
        .hosting()
        .admit_write(Host::of(parts)?.user_id(), state.now_millis())
}

/// Asks the blocklist about a site of the caller that may come back online ([`admit_stored`]).
async fn admit_own(state: &AppState, key: &SiteKeyPath, parts: &Parts) -> Result<(), Problem> {
    let whose = Host::of(parts)?.whose();
    let key = key.clone();
    let site = run(state, move |db| find(db, &key, whose)).await?;
    admit_stored(state, &site).await
}

/// Lets `step` happen to a site of the caller. It has no pace here, because deleting a site and taking it offline must work at any
/// time. Repeated, they change nothing and leave no trace in the audit log; what they undo has a pace.
pub(crate) async fn act(
    state: &AppState,
    key: SiteKeyPath,
    parts: &Parts,
    ctx: WriteContext,
    step: impl FnOnce(&Database, SiteTarget<'_>, &Host, &WriteContext) -> Result<SiteStep, DbError>
    + Send
    + 'static,
) -> Result<Response, Problem> {
    change(state, key, parts, ctx, step).await.map(response)
}

/// [`act`], for an answer that says more.
pub(crate) async fn change(
    state: &AppState,
    key: SiteKeyPath,
    parts: &Parts,
    ctx: WriteContext,
    step: impl FnOnce(&Database, SiteTarget<'_>, &Host, &WriteContext) -> Result<SiteStep, DbError>
    + Send
    + 'static,
) -> Result<SiteWritten, Problem> {
    let host = Host::of(parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let written = write(state, parts, move |db| {
        let before = find(db, &key, host.whose())?;
        let target = SiteTarget {
            id: before.id,
            preconditions: Some(&preconditions),
        };
        let done = step(db, target, &host, &ctx).map_err(failed)?;
        let (change, site) = stepped(done, || key.unknown())?;
        let after = (change != Change::Deleted).then_some(&site);
        written(change.into(), Some(&before), after, View::Own, &ctx)
    })
    .await?;
    if written.result == WriteChange::Deleted && !written.dry_run {
        state.hosting().wake();
    }
    Ok(written)
}

/// `DELETE /api/v1/sites/{domain}/{name}`.
#[utoipa::path(
    delete,
    path = "/api/v1/sites/{domain}/{name}",
    tag = "sites",
    operation_id = "deleteSite",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted and until when the name would be held, change nothing. Like the deletion it does not say whether a moderator keeps the name from everybody"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Delete only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Deleted for good, with all its files (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_site(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    act(&state, key, &parts, ctx, |db, target, host, ctx| {
        db.delete_site(target, host.whose(), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

async fn lifetime_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    admit_change(state, &parts)?;
    let ctx = write_context(state, &parts)?;
    let request: LifetimeRequest = parse_body(&parts, body).await?;
    let lifetime = request
        .chosen()
        .ok_or_else(|| Problem::internal(&"a checked lifetime is none"))?;
    admit_own(state, &key, &parts).await?;
    act(state, key, &parts, ctx, move |db, target, host, ctx| {
        db.set_lifetime(target, lifetime, &host.owner(), ctx)
    })
    .await
}

/// `PUT /api/v1/sites/{domain}/{name}/lifetime`.
#[utoipa::path(
    put,
    path = "/api/v1/sites/{domain}/{name}/lifetime",
    tag = "sites",
    operation_id = "setSiteLifetime",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Report the new end, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = LifetimeRequest, description = "The new end, counted from now: earlier or later than the old one"),
    responses(
        (status = 200, description = "The site has the new end (or a dry run). One that was over is online again, unless somebody took it offline", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published (conflict), or it is offline and has something that is blocked (content-blocked)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "No such lifetime, or one the site cannot have", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn set_site_lifetime(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    lifetime_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/sites/{domain}/{name}/take-down`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/take-down",
    tag = "sites",
    operation_id = "takeSiteDown",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Offline (or a dry run). The files stay, and the lifetime goes on. A version that is being published does not go online either", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn take_site_down(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let ctx = match write_context(&state, &parts) {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    act(&state, key, &parts, ctx, |db, target, host, ctx| {
        db.take_site_down(target, host.whose(), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

async fn appeal_inner(
    state: &AppState,
    key: SiteKeyPath,
    request: Request<Body>,
) -> Result<Response, Problem> {
    let (parts, body) = request.into_parts();
    admit_change(state, &parts)?;
    let ctx = write_context(state, &parts)?;
    let request: AppealRequest = parse_body(&parts, body).await?;
    act(state, key, &parts, ctx, move |db, target, host, ctx| {
        db.appeal_block(target, host.whose(), &request.text, ctx)
    })
    .await
}

/// `POST /api/v1/sites/{domain}/{name}/appeal`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/appeal",
    tag = "sites",
    operation_id = "appealSiteBlock",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    request_body(content = AppealRequest, description = "What the moderators read. It cannot be changed afterwards"),
    responses(
        (status = 200, description = "The moderators can read it (or a dry run). The site stays blocked until one of them ends that", body = SiteWritten),
        (status = 400, description = "Malformed body, header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "No moderator has blocked the site, or there is an appeal against this block already (conflict)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 413, description = "Body too large", body = ProblemBody, content_type = "application/problem+json"),
        (status = 415, description = "Body is not JSON", body = ProblemBody, content_type = "application/problem+json"),
        (status = 422, description = "No text, one that is too long, or one with characters that do not show", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn appeal_site_block(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    appeal_inner(&state, key, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/sites/{domain}/{name}/put-up`.
#[utoipa::path(
    post,
    path = "/api/v1/sites/{domain}/{name}/put-up",
    tag = "sites",
    operation_id = "putSiteUp",
    params(
        SiteKeyPath,
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Online again with the version it had (or a dry run)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The token lacks the permission sites:write, the caller may not host there any more, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "The caller has no such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published, or its time is over and it needs a new end (conflict), or it is offline and has something that is blocked (content-blocked)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many changes to the sites of the account in a short time; see Retry-After", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn put_site_up(
    State(state): State<AppState>,
    Path(key): Path<SiteKeyPath>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    let admitted = admit_change(&state, &parts).and_then(|()| write_context(&state, &parts));
    let ctx = match admitted {
        Ok(ctx) => ctx,
        Err(problem) => return problem.into_response(),
    };
    if let Err(problem) = admit_own(&state, &key, &parts).await {
        return problem.into_response();
    }
    act(&state, key, &parts, ctx, |db, target, host, ctx| {
        db.put_site_up(target, &host.owner(), ctx)
    })
    .await
    .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/admin/sites`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/sites",
    tag = "sites",
    operation_id = "listAllSites",
    params(
        ("after" = Option<i64>, Query, description = "Continue after the site with this id (`next` of the page before)"),
        ("limit" = Option<u16>, Query, description = "Sites per page, 1 to 200; default 50"),
        ("hosting" = Option<String>, Query, description = "`lost`: only sites whose owner may not host them where they are any more (`meta.hosting_lost`). `allowed`: only the others"),
    ),
    responses(
        (status = 200, description = "A page of everybody's sites with the login names of their owners, the oldest first", body = SiteList),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:read", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn list_all_sites(State(state): State<AppState>, request: Request<Body>) -> Response {
    let (parts, _body) = request.into_parts();
    list_inner(&state, &parts, true)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `GET /api/v1/admin/sites/{id}`.
#[utoipa::path(
    get,
    path = "/api/v1/admin/sites/{id}",
    tag = "sites",
    operation_id = "getAnySite",
    params(("id" = String, Path, description = "The id of the site")),
    responses(
        (status = 200, description = "The site, whoever owns it", body = SiteDocument),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:read", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 500, description = "What the database has of the site cannot be read (unreadable-document); it can still be deleted", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn get_any_site(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let read = match site_id(&id) {
        Ok(id) => run(&state, move |db| admin_read(db, id)).await,
        Err(problem) => Err(problem),
    };
    match read {
        Ok(site) => {
            let etag = site.meta.resource.etag.clone();
            with_etag(StatusCode::OK, site, &etag)
        }
        Err(problem) => problem.into_response(),
    }
}

/// The id in a path or an argument; whatever is none belongs to no site.
pub(crate) fn site_id(text: &str) -> Result<i64, Problem> {
    text.parse().map_err(|_no_number| not_found(SITE, text))
}

async fn admin_inner(
    state: &AppState,
    id: &str,
    step: AdminStep,
    parts: &Parts,
) -> Result<Response, Problem> {
    let ctx = write_context(state, parts)?;
    let preconditions = preconditions(&parts.headers)?;
    let id = site_id(id)?;
    let written = write(state, parts, move |db| {
        admin_step(db, id, step, &preconditions, &ctx)
    })
    .await?;
    if step == AdminStep::Delete && !written.dry_run {
        state.hosting().wake();
    }
    Ok(response(written))
}

/// `DELETE /api/v1/admin/sites/{id}`.
#[utoipa::path(
    delete,
    path = "/api/v1/admin/sites/{id}",
    tag = "sites",
    operation_id = "deleteAnySite",
    params(
        ("id" = String, Path, description = "The id of the site"),
        ("dry_run" = Option<bool>, Query, description = "Report what would be deleted and until when the name would be held, change nothing. Like the deletion it does not say whether a moderator keeps the name from everybody"),
        ("If-Match" = Option<String>, Header, description = "Delete only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Delete only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Deleted for good, with all its files (or a dry run). It works for a site too whose data cannot be read (`unreadable` in the list)", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn delete_any_site(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    admin_inner(&state, &id, AdminStep::Delete, &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

/// `POST /api/v1/admin/sites/{id}/take-down`.
#[utoipa::path(
    post,
    path = "/api/v1/admin/sites/{id}/take-down",
    tag = "sites",
    operation_id = "takeAnySiteDown",
    params(
        ("id" = String, Path, description = "The id of the site"),
        ("dry_run" = Option<bool>, Query, description = "Check only, change nothing"),
        ("If-Match" = Option<String>, Header, description = "Write only if the current ETag matches"),
        ("If-None-Match" = Option<String>, Header, description = "Write only if the current ETag does not match"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Offline (or a dry run). Its owner can put it up again", body = SiteWritten),
        (status = 400, description = "Malformed header or query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The account or token lacks the permission admin:zones:write, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 404, description = "No such site", body = ProblemBody, content_type = "application/problem+json"),
        (status = 409, description = "The site was never published (conflict), or it is offline and has something that is blocked (content-blocked)", body = ProblemBody, content_type = "application/problem+json"),
        (status = 412, description = "If-Match / If-None-Match failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 500, description = "What the database has of the site cannot be read (unreadable-document), so it is not served anyway; it can still be deleted", body = ProblemBody, content_type = "application/problem+json"),
    ),
)]
pub async fn take_any_site_down(
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Request<Body>,
) -> Response {
    let (parts, _body) = request.into_parts();
    admin_inner(&state, &id, AdminStep::TakeDown, &parts)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}
