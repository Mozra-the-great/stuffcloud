//! A copy of everything that is stored about an account, for its owner (A-11, ADR 0045): `POST
//! /api/v1/account/export` and `stuffcloud-app user export <login>` give the same document
//! ([`AccountExport`]).
//!
//! - **What is in it** is decided by `stuffcloud_db::TABLES`: all of it except hashes, secrets, numbers only
//!   the app can use and what is about somebody else. A test looks for every value.
//! - **It is written in pieces** ([`Pieces`]). All but the audit rows has a fixed bound; those are read page by page,
//!   and the next page is read when the client took the one before. Nothing is stored on the way.
//! - **A broken copy is not a whole one**: when the database fails, or the client takes nothing for
//!   [`STALLED`], the answer breaks off as a broken transfer ([`BrokenOff`]), never as a shorter document.
//! - It is `Requirement::StepUp(account:write)`: a copied session, or a token, must not carry the whole account
//!   away. How often is limited per account ([`crate::throttle::EXPORT_RULE`]).
//! - **The files of the sites** come along when the client asks for them (`?files=true`): then the answer is an archive with this
//!   document in it (`crate::account_archive`). Every document says whether the files are with it, and if not, why
//!   ([`FilesLeftOut`]).

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderValue, Request};
use axum::response::{IntoResponse, Response};
use futures_core::Stream;
use serde::Serialize;
use stuffcloud_core::account::Login;
use stuffcloud_core::hosting::Visibility;
use stuffcloud_core::query::ExportQuery;
use stuffcloud_core::session::{Role, SignedInWith, UserKind};
use stuffcloud_core::site_text::SavedText;
use stuffcloud_db::auth::{USER_KIND, actor, session_actor};
use stuffcloud_db::{
    AccountData, AuditEntry, Database, Site, SiteUsage, Validity, WriteContext, provider_actor,
};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use crate::account_archive::{self, Copy, is_published};
use crate::accounts::throttled;
use crate::auth::Authentication;
use crate::hosting_loss::HostingLostDocument;
use crate::problem::{Problem, ProblemBody, ProblemKind};
use crate::resource::rfc3339;
use crate::second_factor::{SecondFactorState, describe_state};
use crate::sign_in_changes::{SignInChangeEntry, document as describe_changes};
use crate::sites::{ReadState, read_of};
use crate::state::AppState;
use crate::token_api::{write, write_context_with};
use crate::tokens::{TokenDocument, cascaded};

/// Route of the copy below `/api/v1`.
pub const EXPORT_PATH: &str = "/account/export";

/// The version of [`AccountExport`]; it goes up when a field changes its meaning or goes.
pub const EXPORT_FORMAT: u32 = 1;

/// How long a client may take nothing before its copy breaks off.
pub const STALLED: Duration = Duration::from_secs(30);

/// The account itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedProfile {
    /// Internal id: what the audit log names the account by.
    pub id: i64,
    /// The login name.
    pub login: String,
    /// The e-mail address.
    pub email: Option<String>,
    /// The role.
    pub role: Role,
    /// Person or service account.
    pub kind: UserKind,
    /// When it was made (RFC 3339, UTC, like every time here).
    pub created_at: String,
    /// When it changed last.
    pub updated_at: String,
    /// When it was disabled.
    pub disabled_at: Option<String>,
    /// When it last stopped being an admin.
    pub admin_until: Option<String>,
    /// Since when it logs in through the sign-in provider only (ADR 0081).
    pub provider_only_since: Option<String>,
    /// When the provider last said who the person is: a login, a confirmation or a link.
    pub provider_seen_at: Option<String>,
    /// When the password was set.
    pub password_set_at: Option<String>,
    /// The last login with the password.
    pub password_last_used_at: Option<String>,
}

/// A passkey, without its key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedPasskey {
    /// The key of the resource: 32 hexadecimal digits.
    pub id: String,
    /// What its owner calls it.
    pub name: String,
    /// The host it was made for.
    pub rp_id: String,
    /// Whether it was synced between devices at its last use.
    pub synced: bool,
    /// When it was added.
    pub created_at: String,
    /// When it was last renamed.
    pub updated_at: String,
    /// The last login or confirmation with it.
    pub last_used_at: Option<String>,
}

/// An account at an identity provider that logs in to this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedIdentity {
    /// The provider.
    pub issuer: String,
    /// What the provider calls the person.
    pub subject: String,
    /// When it was linked.
    pub created_at: String,
    /// The last login with it.
    pub last_login_at: Option<String>,
}

/// A browser session. Neither the address nor the browser is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedSession {
    /// When it began.
    pub created_at: String,
    /// Its last recorded use.
    pub last_seen_at: String,
    /// When its owner last confirmed it.
    pub stepped_up_at: Option<String>,
    /// How its owner logged in; absent when that was not stored yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_in_with: Option<SignedInWith>,
}

/// A link that works until it ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedLink {
    /// When it was made.
    pub created_at: String,
    /// When it ends.
    pub expires_at: String,
}

/// Why the files of a version are not with the copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilesLeftOut {
    /// The copy was asked for without `files=true`.
    NotRequested,
    /// The instance hosts no sites any more.
    HostingOff,
    /// The storage of the sites was not open.
    StorageUnavailable,
    /// The operator made the copy with the command on the host, which does not open the storage.
    HostCommand,
    /// The storage does not have them any more.
    Lost,
    /// The account has so many files that the directory of the archive would be too large. Another copy does not have them
    /// either.
    TooMany,
    /// The storage could not read which files there are, or a new version of the site did not finish going online.
    Unreadable,
    /// The other copies that were being sent had taken the memory for this. Another copy can have them.
    Busy,
}

impl FilesLeftOut {
    /// The name, as in the document.
    const fn as_str(self) -> &'static str {
        match self {
            Self::NotRequested => "not_requested",
            Self::HostingOff => "hosting_off",
            Self::StorageUnavailable => "storage_unavailable",
            Self::HostCommand => "host_command",
            Self::Lost => "lost",
            Self::TooMany => "too_many",
            Self::Unreadable => "unreadable",
            Self::Busy => "busy",
        }
    }

    /// What to tell the reader when all files are left out for this reason.
    const fn note(self) -> &'static str {
        match self {
            Self::NotRequested => {
                "The files of the sites are NOT in this copy. Ask for a copy with files=true to get them too."
            }
            Self::HostingOff => {
                "The files of the sites are NOT in this copy, because this instance has switched hosting off. Ask its operator for them."
            }
            Self::StorageUnavailable => {
                "The files of the sites are NOT in this copy, because their storage was not available. Ask for another copy later."
            }
            Self::HostCommand => {
                "The files of the sites are NOT in this copy, because the command on the host does not read them. The operator finds them in the directory of the sites."
            }
            Self::Lost | Self::TooMany | Self::Unreadable | Self::Busy => {
                "Some files of the sites are NOT in this copy. left_out says at each site which ones and why."
            }
        }
    }
}

/// Where the files of a version are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedTree {
    /// Their folder in the archive; null: they are not in it.
    #[schema(example = "sites/garden.example.org/published")]
    pub folder: Option<String>,
    /// Why they are not in it.
    pub left_out: Option<FilesLeftOut>,
}

impl ExportedTree {
    pub(crate) fn in_folder(folder: &str) -> Self {
        Self {
            folder: Some(folder.to_owned()),
            left_out: None,
        }
    }

    pub(crate) const fn left_out(reason: FilesLeftOut) -> Self {
        Self {
            folder: None,
            left_out: Some(reason),
        }
    }
}

/// Whether the files of the sites are with the copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedFiles {
    /// Whether nothing is missing.
    pub complete: bool,
    /// The same as a sentence.
    pub note: String,
}

/// The files of a site: those of its published version and those of the one that was not published yet. `None`: there is no such
/// version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteFiles {
    pub(crate) published: Option<ExportedTree>,
    pub(crate) draft: Option<ExportedTree>,
}

impl SiteFiles {
    pub(crate) fn left_out(site: &Site, reason: FilesLeftOut) -> Self {
        Self {
            published: is_published(site).then(|| ExportedTree::left_out(reason)),
            draft: site
                .version
                .as_ref()
                .map(|_version| ExportedTree::left_out(reason)),
        }
    }

    /// Why some of them are left out.
    fn reasons(&self) -> impl Iterator<Item = FilesLeftOut> + use<> {
        let of = |tree: &Option<ExportedTree>| tree.as_ref().and_then(|tree| tree.left_out);
        [of(&self.published), of(&self.draft)].into_iter().flatten()
    }
}

/// What became of the files of the sites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Files {
    /// They are all left out.
    LeftOut(FilesLeftOut),
    /// The sites whose files were sent, as they were then.
    Sent(Vec<(Site, SiteFiles)>),
}

impl Files {
    /// The sites of the document.
    fn sites(self, sites: Vec<Site>) -> Vec<(Site, SiteFiles)> {
        match self {
            Self::LeftOut(reason) => sites
                .into_iter()
                .map(|site| {
                    let files = SiteFiles::left_out(&site, reason);
                    (site, files)
                })
                .collect(),
            Self::Sent(sites) => sites,
        }
    }

    /// Why files are missing, every reason once; none: nothing is missing.
    fn reasons(&self, data: &AccountData) -> BTreeSet<FilesLeftOut> {
        let mut reasons: BTreeSet<_> = match self {
            Self::LeftOut(reason) => data
                .sites
                .iter()
                .flat_map(|site| SiteFiles::left_out(site, *reason).reasons())
                .collect(),
            Self::Sent(sites) => sites
                .iter()
                .flat_map(|(_site, files)| files.reasons())
                .collect(),
        };
        if !data.unreadable_sites.is_empty() {
            let _new = reasons.insert(FilesLeftOut::Unreadable);
        }
        reasons
    }

    /// What is missing, as a sentence for a person; `None`: nothing.
    fn note(&self, data: &AccountData) -> Option<String> {
        const UNREADABLE: &str = "The server cannot read what it has stored about some sites, so they are NOT in this copy at all. unreadable_sites has their numbers; the operator of this instance can look at them.";
        if data.unreadable_sites.is_empty() {
            let reasons = self.reasons(data);
            return reasons.first().map(|reason| reason.note().to_owned());
        }
        // That of the others, if anything is missing there.
        let others = match self {
            Self::LeftOut(reason) if !data.sites.is_empty() => Some(*reason),
            Self::LeftOut(_) => None,
            Self::Sent(sites) => sites
                .iter()
                .flat_map(|(_site, files)| files.reasons())
                .min(),
        };
        Some(others.map_or_else(
            || UNREADABLE.to_owned(),
            |reason| format!("{UNREADABLE} {}", reason.note()),
        ))
    }

    /// The comment of the archive, empty when nothing is missing: a line with the reasons for a program (the web page reads it), then
    /// a sentence for a person.
    pub(crate) fn comment(&self, data: &AccountData) -> String {
        let reasons = self.reasons(data);
        let Some(note) = self.note(data) else {
            return String::new();
        };
        let names: Vec<&str> = reasons.iter().map(|reason| reason.as_str()).collect();
        format!("left_out: {}\n{}", names.join(", "), note)
    }

    fn describe(&self, data: &AccountData) -> ExportedFiles {
        let missing = self.note(data);
        ExportedFiles {
            complete: missing.is_none(),
            note: missing.unwrap_or_else(|| {
                "No files of sites are missing: they are all in this archive, or there are none."
                    .to_owned()
            }),
        }
    }
}

/// A site of the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedSite {
    /// Where it is.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// The domain of its zone.
    #[schema(example = "example.org")]
    pub zone: String,
    /// Whether the account chose the name; otherwise it was drawn.
    pub chosen_name: bool,
    /// Who may see it.
    pub visibility: Visibility,
    /// When it was made.
    pub created_at: String,
    /// When it changed last.
    pub updated_at: String,
    /// When it was published for the first time.
    pub first_published_at: Option<String>,
    /// Until when the name was held for the account when it took it back for this site.
    pub name_held_until: Option<String>,
    /// Its state: `draft` (never published), `published`, `expired` or `unpublished` (taken offline).
    #[schema(example = "published")]
    pub state: String,
    /// Whether visitors have to give a password. Which one, nobody knows but the hash of it.
    pub has_password: bool,
    /// What it shows when it is a text; null: it is none, or nothing was published. The content is in the raw files.
    pub text: Option<ExportedText>,
    /// When it ends or ended; null: never, or not published yet.
    pub expires_at: Option<String>,
    /// Since when the account may not host it where it is any more, and when it goes offline for that; null: it may.
    pub hosting_lost: Option<HostingLostDocument>,
    /// Since when it is offline because a moderator took it down (RFC 3339, UTC); null: nobody did.
    pub blocked_since: Option<String>,
    /// What the moderator wrote to the owner about that.
    pub blocked_message: Option<String>,
    /// When the account sent an appeal against that.
    pub appealed_at: Option<String>,
    /// What it says.
    pub appeal: Option<String>,
    /// What the published version uses.
    pub usage: ExportedUsage,
    /// Where its files are; null: there is no published version.
    pub files: Option<ExportedTree>,
    /// The version that was not published yet.
    pub draft: Option<ExportedDraft>,
}

/// The text that a site shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedText {
    /// Its title.
    pub title: String,
    /// Its files, in the order of the page.
    pub files: Vec<ExportedTextFile>,
    /// Whether its pictures were wanted on the page.
    pub pictures: bool,
    /// Since when it has an edit link, with which others can change it; null: it has none. The link itself is stored nowhere.
    pub edit_link_since: Option<String>,
    /// Whether it could be read once only.
    pub once: bool,
    /// When somebody read it, whoever that was; its title and files are gone since then. null: nobody has, or everybody could.
    pub read_at: Option<String>,
    /// How it stands with the reading of a text that can be read once; null: everybody can read it.
    pub read_state: Option<ReadState>,
}

/// A file of a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedTextFile {
    /// Its name. Its content is the file `raw/<name>.txt` of the site; for a text that can be read once it is in a directory with 32 characters.
    #[schema(example = "notes.md")]
    pub name: String,
    /// The language that was chosen for it; null: none was.
    pub language: Option<String>,
}

impl ExportedText {
    fn new(text: SavedText, edit_link_at: Option<i64>) -> Result<Self, Problem> {
        let (read_at, read_state) = read_of(&text)?;
        Ok(Self {
            title: text.record.title,
            files: text
                .record
                .files
                .into_iter()
                .map(|file| ExportedTextFile {
                    name: file.name,
                    language: file.language,
                })
                .collect(),
            pictures: text.record.pictures,
            edit_link_since: time(edit_link_at)?,
            once: text.once.is_some(),
            read_at,
            read_state,
        })
    }
}

/// How much is stored of a site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedUsage {
    /// The bytes of all files.
    pub bytes: u64,
    /// The number of files.
    pub files: u64,
    /// The number of directories.
    pub folders: u64,
}

impl From<SiteUsage> for ExportedUsage {
    fn from(usage: SiteUsage) -> Self {
        Self {
            bytes: usage.bytes,
            files: usage.files,
            folders: usage.folders,
        }
    }
}

/// A version of a site that was not published yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedDraft {
    /// When it was started.
    pub created_at: String,
    /// When it changed last.
    pub updated_at: String,
    /// What it uses.
    pub usage: ExportedUsage,
    /// Where its files are.
    pub files: Option<ExportedTree>,
}

/// The name of a deleted site that only the account can take until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedHeldName {
    /// Where the site was.
    #[schema(example = "garden.example.org")]
    pub address: String,
    /// When everybody can have it.
    pub held_until: String,
}

/// The limits an admin set for the account alone; without a value the instance decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedLimits {
    /// How many sites it may have.
    pub sites: Option<u32>,
    /// How many megabytes all its sites may have together.
    pub storage_megabytes: Option<u32>,
    /// How many megabytes one site may have.
    pub site_megabytes: Option<u32>,
    /// How many files one site may have.
    pub site_files: Option<u32>,
    /// How many directories one site may have.
    pub site_folders: Option<u32>,
    /// When any of that was set last.
    pub updated_at: Option<String>,
}

/// Who did something that the audit log tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportedActor {
    /// The account itself.
    Account,
    /// An API token of the account.
    ApiToken,
    /// A login through the identity provider: its groups gave the role.
    Provider,
    /// Another account; which one is not said.
    SomebodyElse,
    /// The server, or its operator on the host.
    Server,
}

/// A row of the audit log about the account, or of something it did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExportedEvent {
    /// When.
    pub at: String,
    /// What happened, such as `session.created`.
    pub action: String,
    /// The kind of thing it happened to, such as `session`.
    pub kind: String,
    /// Who did it.
    pub by: ExportedActor,
    /// The role or state before, when it is about the account.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The role or state after.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// `POST /api/v1/account/export`: everything that is stored about the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AccountExport {
    /// The version of this document.
    #[schema(example = 1)]
    pub format: u32,
    /// When the copy was made.
    pub exported_at: String,
    /// The account.
    pub profile: ExportedProfile,
    /// The authenticator app and the recovery codes, never a secret or a code.
    pub second_factor: SecondFactorState,
    /// The last use of the authenticator app.
    pub authenticator_last_used_at: Option<String>,
    /// The passkeys.
    pub passkeys: Vec<ExportedPasskey>,
    /// The accounts at identity providers.
    pub identities: Vec<ExportedIdentity>,
    /// The sessions.
    pub sessions: Vec<ExportedSession>,
    /// The live API tokens, never a secret.
    pub api_tokens: Vec<TokenDocument>,
    /// The last changes to the ways to log in.
    pub sign_in_changes: Vec<SignInChangeEntry>,
    /// The pending invitations the account made; for whom is not said.
    pub invitations: Vec<ExportedLink>,
    /// The link to set a new password that waits for the account.
    pub password_reset: Option<ExportedLink>,
    /// The sites.
    pub sites: Vec<ExportedSite>,
    /// The numbers of the sites that are not in this copy, because the server cannot read what it has stored about them. Its
    /// operator can look at them and delete them. Normally none.
    pub unreadable_sites: Vec<i64>,
    /// Whether their files are with this copy.
    pub site_files: ExportedFiles,
    /// The names of deleted sites that are held for the account.
    pub held_site_names: Vec<ExportedHeldName>,
    /// The limits an admin set for the account alone.
    pub limits: ExportedLimits,
    /// The domains of the zones that name the account among those who may host there.
    pub hosting_zones: Vec<String>,
    /// The audit log, newest first: what the account did and what was done to it.
    pub audit_log: Vec<ExportedEvent>,
}

fn time(at: Option<i64>) -> Result<Option<String>, Problem> {
    at.map(rfc3339).transpose()
}

fn link(valid: Validity) -> Result<ExportedLink, Problem> {
    Ok(ExportedLink {
        created_at: rfc3339(valid.created_at)?,
        expires_at: rfc3339(valid.expires_at)?,
    })
}

/// A site as its owner knows it.
fn site((site, files): (Site, SiteFiles)) -> Result<ExportedSite, Problem> {
    let blocked_message = site.blocked_message().map(str::to_owned);
    let appealed_at = time(site.appeal().map(|appeal| appeal.at))?;
    let appeal = site.appeal().map(|appeal| appeal.text.clone());
    Ok(ExportedSite {
        address: site.address,
        zone: site.zone,
        chosen_name: site.chosen,
        visibility: site.visibility,
        created_at: rfc3339(site.created_at)?,
        updated_at: rfc3339(site.updated_at)?,
        first_published_at: time(site.first_published_at)?,
        name_held_until: time(site.name_held_until)?,
        state: site.state.as_str().to_owned(),
        has_password: site.password.is_some(),
        text: site
            .text
            .map(|text| ExportedText::new(text, site.edit_link_at))
            .transpose()?,
        expires_at: time(site.expires_at)?,
        hosting_lost: site
            .hosting_lost
            .map(HostingLostDocument::new)
            .transpose()?,
        blocked_since: time(site.blocked.as_ref().map(|blocked| blocked.at))?,
        blocked_message,
        appealed_at,
        appeal,
        usage: site.usage.into(),
        files: files.published,
        draft: site
            .version
            .map(|version| {
                Ok::<_, Problem>(ExportedDraft {
                    created_at: rfc3339(version.created_at)?,
                    updated_at: rfc3339(version.updated_at)?,
                    usage: version.usage.into(),
                    files: files.draft,
                })
            })
            .transpose()?,
    })
}

/// The document without its audit rows.
fn describe(data: AccountData, files: Files, now: i64) -> Result<AccountExport, Problem> {
    let site_files = files.describe(&data);
    let user = data.account.user;
    Ok(AccountExport {
        format: EXPORT_FORMAT,
        exported_at: rfc3339(now)?,
        profile: ExportedProfile {
            id: user.id,
            login: user.login,
            email: data.account.email,
            role: user.role,
            kind: user.kind,
            created_at: rfc3339(user.created_at)?,
            updated_at: rfc3339(data.account.updated_at)?,
            disabled_at: time(data.account.disabled_at)?,
            admin_until: time(data.account.admin_until)?,
            provider_only_since: time(data.account.provider_access.map(|access| access.since))?,
            provider_seen_at: time(data.provider_seen_at)?,
            password_set_at: time(data.password_set_at)?,
            password_last_used_at: time(data.password_last_used_at)?,
        },
        second_factor: describe_state(data.second_factor)?,
        authenticator_last_used_at: time(data.totp_last_used_at)?,
        passkeys: data
            .passkeys
            .into_iter()
            .map(|passkey| {
                Ok(ExportedPasskey {
                    id: passkey.public_id.to_string(),
                    name: passkey.name,
                    rp_id: passkey.rp_id,
                    synced: passkey.backed_up,
                    created_at: rfc3339(passkey.created_at)?,
                    updated_at: rfc3339(passkey.updated_at)?,
                    last_used_at: time(passkey.last_used_at)?,
                })
            })
            .collect::<Result<_, Problem>>()?,
        identities: data
            .identities
            .into_iter()
            .map(|identity| {
                Ok(ExportedIdentity {
                    issuer: identity.issuer,
                    subject: identity.subject,
                    created_at: rfc3339(identity.created_at)?,
                    last_login_at: time(identity.last_login_at)?,
                })
            })
            .collect::<Result<_, Problem>>()?,
        sessions: data
            .sessions
            .into_iter()
            .map(|session| {
                Ok(ExportedSession {
                    created_at: rfc3339(session.created_at)?,
                    last_seen_at: rfc3339(session.last_seen_at)?,
                    stepped_up_at: time(session.stepped_up_at)?,
                    signed_in_with: session.signed_in_with,
                })
            })
            .collect::<Result<_, Problem>>()?,
        api_tokens: cascaded(&data.tokens)?,
        sign_in_changes: describe_changes(data.sign_in_changes)?.changes,
        invitations: data
            .invitations
            .into_iter()
            .map(link)
            .collect::<Result<_, Problem>>()?,
        password_reset: data.reset_link.map(link).transpose()?,
        sites: files
            .sites(data.sites)
            .into_iter()
            .map(site)
            .collect::<Result<_, Problem>>()?,
        unreadable_sites: data.unreadable_sites,
        site_files,
        held_site_names: data
            .held_names
            .into_iter()
            .map(|held| {
                Ok(ExportedHeldName {
                    address: held.address,
                    held_until: rfc3339(held.held_until)?,
                })
            })
            .collect::<Result<_, Problem>>()?,
        limits: ExportedLimits {
            sites: data.limits.sites,
            storage_megabytes: data.limits.storage_megabytes,
            site_megabytes: data.limits.site_megabytes,
            site_files: data.limits.site_files,
            site_folders: data.limits.site_folders,
            updated_at: time(data.limits_changed_at)?,
        },
        hosting_zones: data.hosting_zones,
        audit_log: Vec::new(),
    })
}

/// A row of the audit log as the account `user_id` sees it: without the numbers of other accounts and things.
fn event(user_id: i64, row: AuditEntry) -> Result<ExportedEvent, Problem> {
    let by = match row.actor {
        None => ExportedActor::Server,
        Some(who) if who == actor(user_id) || who == session_actor(user_id) => {
            ExportedActor::Account
        }
        Some(who) if who == provider_actor(user_id) => ExportedActor::Provider,
        Some(who) if who.starts_with(&format!("{}/", actor(user_id))) => ExportedActor::ApiToken,
        Some(_other) => ExportedActor::SomebodyElse,
    };
    // An admin's own rows also tell how the role of others changed.
    let own = row.kind == USER_KIND && row.key == user_id.to_string();
    Ok(ExportedEvent {
        at: rfc3339(row.at)?,
        action: row.action,
        kind: row.kind,
        by,
        before: row.before.filter(|_value| own),
        after: row.after.filter(|_value| own),
    })
}

/// How the text of [`AccountExport`] ends while it has no audit rows.
const END: &str = "]}";

/// What comes next in a copy. The end is a word of its own: a copy that only stops is not whole.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    /// More of the text, which can be empty.
    Text(String),
    /// The last text was given out.
    End,
}

/// The text of a copy, piece by piece.
#[derive(Debug)]
pub struct Pieces {
    user_id: i64,
    /// Everything before the first audit row, until it was given out.
    head: Option<String>,
    /// Where the next page of audit rows starts; `None`: only the end is missing.
    before: Option<i64>,
    /// Whether an audit row was written, so the next one needs a comma.
    rows: bool,
    done: bool,
}

impl Pieces {
    /// The copy of what `data` holds.
    ///
    /// # Errors
    ///
    /// 500 for a stored time that is none.
    pub fn new(data: AccountData, files: Files, now: i64) -> Result<Self, Problem> {
        let (user_id, before) = (data.account.user.id, data.audit_before);
        let mut head = serde_json::to_string(&describe(data, files, now)?)
            .map_err(|error| Problem::internal(&error))?;
        // `audit_log` is the last field, and empty: the rows go between its brackets.
        head.truncate(head.len().saturating_sub(END.len()));
        Ok(Self {
            user_id,
            head: Some(head),
            before: Some(before),
            rows: false,
            done: false,
        })
    }

    /// The next piece; [`Piece::End`] after the last text, however often it is asked for.
    ///
    /// # Errors
    ///
    /// 500 when the database fails.
    pub fn next_piece(&mut self, db: &Database) -> Result<Piece, Problem> {
        if self.done {
            return Ok(Piece::End);
        }
        if let Some(head) = self.head.take() {
            return Ok(Piece::Text(head));
        }
        let Some(before) = self.before else {
            self.done = true;
            return Ok(Piece::Text(END.to_owned()));
        };
        let page = db
            .account_audit_page(self.user_id, before)
            .map_err(|error| Problem::database(&error))?;
        let mut text = String::new();
        for row in page.entries {
            if std::mem::replace(&mut self.rows, true) {
                text.push(',');
            }
            let row = serde_json::to_string(&event(self.user_id, row)?)
                .map_err(|error| Problem::internal(&error))?;
            text.push_str(&row);
        }
        self.before = page.next;
        Ok(Piece::Text(text))
    }

    /// [`Pieces::next_piece`] on the pool of the database. `None`: it failed, which is in the log already.
    pub(crate) async fn read(mut self, state: &AppState) -> Option<(Self, Piece)> {
        let read = state
            .db(move |db| {
                let piece = self.next_piece(db);
                Ok((self, piece))
            })
            .await;
        let (rest, piece) = read.ok()?;
        Some((rest, piece.ok()?))
    }
}

/// Starts the copy of an account and writes down that it was asked for.
fn begin(db: &Database, user_id: i64, ctx: &WriteContext) -> Result<AccountData, Problem> {
    db.export_account(user_id, ctx)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(|| Problem::with_detail(ProblemKind::NotFound, "the account does not exist"))
}

/// The copy of the account of a person, for the operator. The files of its sites are not in it: a command on the host never opens
/// their storage (ADR 0057).
///
/// # Errors
///
/// 404 (also for a service account), 500.
pub fn begin_for(db: &Database, login: &str, ctx: &WriteContext) -> Result<Pieces, Problem> {
    let unknown = || {
        Problem::with_detail(
            ProblemKind::NotFound,
            format!("no person has the login name {login:?}"),
        )
    };
    let parsed = Login::parse(login).map_err(|_not_a_login| unknown())?;
    let account = db
        .person(&parsed)
        .map_err(|error| Problem::database(&error))?
        .ok_or_else(unknown)?;
    let data = begin(db, account.user.id, ctx)?;
    Pieces::new(data, Files::LeftOut(FilesLeftOut::HostCommand), ctx.now)
}

/// Why a copy or another answer broke off, for the connection: the client sees a transfer that never ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrokenOff;

impl fmt::Display for BrokenOff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the answer broke off")
    }
}

impl std::error::Error for BrokenOff {}

/// What a sender hands over.
#[derive(Debug)]
pub(crate) enum Sent {
    /// More of the copy.
    Data(Bytes),
    /// The copy is whole.
    End,
}

/// The receiving end: the copy as a body. It ends well only after [`Sent::End`]; a sender that is gone
/// before that is an error.
#[derive(Debug)]
struct Transfer {
    pieces: mpsc::Receiver<Sent>,
    over: bool,
}

impl Stream for Transfer {
    type Item = Result<Bytes, BrokenOff>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.over {
            return Poll::Ready(None);
        }
        self.pieces.poll_recv(cx).map(|sent| match sent {
            Some(Sent::Data(data)) => Some(Ok(data)),
            Some(Sent::End) => {
                self.over = true;
                None
            }
            None => {
                self.over = true;
                Some(Err(BrokenOff))
            }
        })
    }
}

/// Reads one piece after the other and hands it over, each when the client took the one before.
async fn send(state: AppState, mut pieces: Pieces, client: mpsc::Sender<Sent>, stalled: Duration) {
    while let Some((rest, piece)) = pieces.read(&state).await {
        pieces = rest;
        let Piece::Text(text) = piece else {
            // Whether the client is still there to read it makes no difference any more.
            let _taken = tokio::time::timeout(stalled, client.send(Sent::End)).await;
            return;
        };
        let taken = tokio::time::timeout(stalled, client.send(Sent::Data(text.into()))).await;
        if !matches!(taken, Ok(Ok(()))) {
            return;
        }
    }
}

/// A body that `sender` writes while it is read.
pub(crate) fn body<F: Future<Output = ()> + Send + 'static>(
    sender: impl FnOnce(mpsc::Sender<Sent>) -> F,
) -> Body {
    let (client, receiver) = mpsc::channel(1);
    let _task = tokio::spawn(sender(client));
    Body::from_stream(Transfer {
        pieces: receiver,
        over: false,
    })
}

async fn export_inner(state: &AppState, request: Request<Body>) -> Result<Response, Problem> {
    let (parts, _body) = request.into_parts();
    let session = Authentication::of(&parts)
        .session()
        .cloned()
        .ok_or_else(|| Problem::with_detail(ProblemKind::Unauthenticated, "this needs a login"))?;
    let user_id = session.user.id;
    let query = ExportQuery::parse(parts.uri.query())
        .map_err(|error| Problem::with_detail(ProblemKind::BadRequest, error.to_string()))?;
    // `export_account` writes its audit row in a dry run too: a copy is never without a trace.
    let ctx = write_context_with(state, &parts, query.dry_run)?;
    // Before the attempt is counted: whoever has to wait for a place got nothing.
    let place = query
        .files
        .then(|| state.hosting().begin_copy(user_id))
        .transpose()?;
    if let Some(wait) = state
        .accounts()
        .throttles()
        .export_attempt(user_id, ctx.now)
    {
        return Err(throttled(state, wait, parts.method.as_str()));
    }
    let now = ctx.now;
    let data = write(state, &parts, move |db| begin(db, user_id, &ctx)).await?;
    let (body, kind, attachment) = if let Some(place) = place {
        let copy = Copy {
            state: state.clone(),
            session,
            data,
            now,
            place,
        };
        (
            body(|client| account_archive::send(copy, client)),
            "application/zip",
            "attachment; filename=\"stuffcloud-account.zip\"",
        )
    } else {
        let pieces = Pieces::new(data, Files::LeftOut(FilesLeftOut::NotRequested), now)?;
        (
            body(|client| send(state.clone(), pieces, client, STALLED)),
            "application/json",
            "attachment; filename=\"stuffcloud-account.json\"",
        )
    };
    let mut response = body.into_response();
    let headers = response.headers_mut();
    let _none = headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    let _none = headers.insert(CONTENT_DISPOSITION, HeaderValue::from_static(attachment));
    Ok(response)
}

/// `POST /api/v1/account/export`.
#[utoipa::path(
    post,
    path = "/api/v1/account/export",
    tag = "account",
    operation_id = "exportAccount",
    params(
        ("files" = Option<bool>, Query, description = "With the files of the sites: the answer is then a ZIP archive with the document and the files in it"),
        ("X-CSRF-Token" = Option<String>, Header, description = "The CSRF token from GET /api/v1/auth/session (required for browser sessions)"),
    ),
    responses(
        (status = 200, description = "Everything that is stored about the account, as a file to save: no password, secret or hash, and nothing about others. It is sent while it is read, so a document that does not end is an incomplete copy: ask again. site_files says whether the files of the sites are with it. The audit log records the request. With files=true an archive (application/zip): the files of every site, published and not published yet, and last the document as account.json. When the instance hosts no sites or their storage is not available, the archive has the document alone, which says so, as does the comment of the archive. A site whose files cannot be listed is left out and named with the reason. The copy breaks off, and the transfer does not end well then, when a site changes or its files cannot be read while they are sent, when the client is too slow, and when the session ends: by a logout, or by its timeouts, because a copy is no use of the session. Only a transfer that ended well is a whole copy",
            content((AccountExport = "application/json"), (Vec<u8> = "application/zip")),
            headers(("Content-Disposition" = String, description = "attachment, with a file name"))),
        (status = 400, description = "Malformed query", body = ProblemBody, content_type = "application/problem+json"),
        (status = 401, description = "Not authenticated", body = ProblemBody, content_type = "application/problem+json"),
        (status = 403, description = "The session needs a step-up (step-up-required), the caller is an API token, or the Origin or CSRF check failed", body = ProblemBody, content_type = "application/problem+json"),
        (status = 429, description = "Too many copies of this account, or as many with files as the server sends at once; see Retry-After", body = ProblemBody, content_type = "application/problem+json",
            headers(("Retry-After" = u64, description = "Seconds until the next one"))),
    ),
)]
pub async fn export_account(State(state): State<AppState>, request: Request<Body>) -> Response {
    export_inner(&state, request)
        .await
        .unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
#[path = "account_data_tests.rs"]
mod tests;
