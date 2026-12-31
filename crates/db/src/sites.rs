//! The sites (H-02, ADR 0047): who has which name in which zone, and with which visibility. Their life, from the
//! first draft to the end, is in [`crate::site_life`].
//!
//! - Whether somebody may create a site or make one public is decided by
//!   [`stuffcloud_core::hosting::may_host`] with the zone and the account as they are stored, inside the
//!   transaction of the write.
//! - A name is refused when a layer reserves it ([`stuffcloud_core::zone::reserved_by`]), when a site has
//!   it, or while it is held for the last owner of a deleted site. The last two are one answer: that
//!   somebody deleted a site lately is nobody's business (#457).
//! - The chosen name of a deleted site is held for its last owner only when the site was published at least a day before
//!   ([`Site::name_hold`], ADR 0055). [`Database::finish_publish`] notes the first time. The name of a site that is blocked or
//!   that open reports are about is always held, and for nobody (`hold_after`, ADR 0082).
//! - Nobody gets the name of a deleted site while its files may still be there (`site_removals`, ADR 0056), not
//!   even its last owner. That is one more case of the same answer.
//! - An account has at most [`Quotas::sites_per_account`] names, or what its own limit says ([`crate::account_limits`]): its
//!   sites and what is held for it below the site base of a zone.
//!   Without the second half, making and deleting sites in turn would block names without an end.
//! - The sites without an account have a limit of their own, all together ([`crate::site_keys`]), so they take no name of an account.
//! - A stored settings group that cannot be read stops new sites with an error and never counts as
//!   the defaults, which would free every name it reserves.
//! - A write elsewhere that would strand sites is refused with the list of them ([`StrandedSites`]).

use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, params};
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::body::{Writable, canonical, parse_stored, parse_writable};
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::hosting::{HostingDenial, HostingGrant, Visibility, may_host};
use stuffcloud_core::lifetime::{End, Lifetimes};
use stuffcloud_core::moderation::SiteBlock;
use stuffcloud_core::policy::{Account, Subject};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::settings::{Quotas, ReservedNames, storage_of};
use stuffcloud_core::site_pass::PasswordVersion;
use stuffcloud_core::site_state::{Life, SiteState, Version};
use stuffcloud_core::site_text::{NextText, PageForm, ReadOnce, SavedText, TextRecord};
use stuffcloud_core::subdomain::{RANDOM_LEN, Subdomain};
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::zone::{
    Domain, ReservedBy, derived_names, held_until, label_towards, name_hold, reserved_by,
    site_address,
};

use crate::account_deletion::count_traces;
use crate::account_limits::quotas_of;
use crate::admin_accounts::is_disabled;
use crate::app_addresses::former_hosts;
use crate::auth::read_user;
use crate::blocklist::judge;
use crate::hosting_periods::{HostingLoss, loss_of};
use crate::routes::answers_for_routes;
use crate::site_life::SiteStep;
use crate::site_reports::open_case_of;
use crate::site_texts::pictures_allowed;
use crate::store::{self, Change, Preconditions, WriteContext, audit, etag_for, finish};
use crate::zones::{StoredZone, read_zone, site_bases};
use crate::{Database, DbError};

/// Audit kind of sites; the key is the internal id.
pub const SITE_KIND: &str = "site";

/// Most sites a refusal lists; [`StrandedSites::total`] counts all.
pub const MAX_LISTED_SITES: usize = 100;

/// A site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// Internal id, never used again.
    pub id: i64,
    /// The domain of its zone.
    pub zone: String,
    /// Its name, unique in the zone.
    pub name: String,
    /// `<name>.<site base>`.
    pub address: String,
    /// Whether its owner chose the name (otherwise it was drawn).
    pub chosen: bool,
    /// The account it belongs to; `None`: anonymous.
    pub owner_id: Option<i64>,
    /// Who may see it.
    pub visibility: Visibility,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Its last change.
    pub updated_at: i64,
    /// When it was published for the first time; `None`: never. It never changes again, whatever happens to
    /// the content, the visibility, the zone or the account. For a site without an account it is there as soon as the site is no draft any
    /// more, also when somebody took it offline before it was online: its time counts from here (ADR 0083).
    pub first_published_at: Option<i64>,
    /// Until when the name was held for the owner when the site was made; `None`: it was not.
    pub name_held_until: Option<i64>,
    /// Its state.
    pub state: SiteState,
    /// From when on it is over; `None`: never, or not known yet in a draft.
    pub expires_at: Option<i64>,
    /// What the grace clock showed when it was over ([`Life::grace_from`]).
    pub grace_from: Option<i64>,
    /// What the published version uses.
    pub usage: SiteUsage,
    /// The version on its way in.
    pub version: Option<SiteVersion>,
    /// Which password it asks for; `None`: it has none. The hash is only in [`Database::serving`].
    pub password: Option<PasswordVersion>,
    /// The published version is this text; `None`: it is not one, or nothing was published.
    pub text: Option<SavedText>,
    /// When the edit link of the text was made; `None`: it has none, and only its owner changes it ([`crate::edit_links`]).
    pub edit_link_at: Option<i64>,
    /// Its owner may not host it where it is any more; `None`: the owner may, or it has none ([`crate::hosting_periods`]).
    pub hosting_lost: Option<HostingLoss>,
    /// A moderator keeps it offline; `None`: nobody does ([`crate::site_reports`]).
    pub blocked: Option<Box<Blocked>>,
}

/// The block of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// Since when (Unix milliseconds).
    pub at: i64,
    /// What a moderator says about it. Only its message is for the owner of the site.
    pub block: SiteBlock,
    /// What the owner of the site says against it.
    pub appeal: Option<Appeal>,
}

/// What the owner of a blocked site says against the block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appeal {
    /// When (Unix milliseconds).
    pub at: i64,
    /// The text, as it was written.
    pub text: String,
}

/// What the files of a site or of a draft use, as the store counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SiteUsage {
    /// The bytes of all files.
    pub bytes: u64,
    /// The number of files.
    pub files: u64,
    /// The number of directories.
    pub folders: u64,
}

impl SiteUsage {
    /// What it counts in the storage of an account ([`storage_of`]).
    #[must_use]
    pub const fn storage(&self) -> u64 {
        storage_of(self.bytes, self.files, self.folders)
    }
}

/// The version of a site that is on its way in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteVersion {
    /// The id of its draft in the store.
    pub draft: String,
    /// How far it is.
    pub stage: Version,
    /// What its files use, as noted last ([`Database::note_draft_usage`]).
    pub usage: SiteUsage,
    /// When it was started (Unix milliseconds).
    pub created_at: i64,
    /// Its last change.
    pub updated_at: i64,
    /// It is this text; `None`: somebody sends its files.
    pub text: Option<NextText>,
}

impl SiteVersion {
    /// Whether the app only writes the page of a text again.
    #[must_use]
    pub fn is_rewrite(&self) -> bool {
        self.text.as_ref().is_some_and(|text| text.rewrite)
    }
}

impl Site {
    /// What its life depends on.
    #[must_use]
    pub fn life(&self) -> Life {
        Life {
            state: self.state,
            expires_at: self.expires_at,
            grace_from: self.grace_from,
            version: self.version.as_ref().map(|version| version.stage),
        }
    }

    /// The part of its address below which it has its name: with the name the key of its files in the store.
    #[must_use]
    pub fn site_base(&self) -> &str {
        self.address
            .split_once('.')
            .map_or("", |(_name, base)| base)
    }

    /// The opaque value of its strong entity tag. It changes with everything somebody can do to the site, with a new
    /// password, with the right of its owner to host it, with a block, and with a new
    /// version that begins, is dropped or goes online, but not with each file that arrives. It has the id in it: the
    /// next site of this name has another one.
    #[must_use]
    pub fn etag(&self) -> String {
        let version = self
            .version
            .as_ref()
            .map(|version| (version.draft.as_str(), version.stage));
        let hosting = self
            .hosting_lost
            .map_or_else(String::new, |loss| format!(" {loss:?}"));
        let block = self.blocked.as_ref().map_or_else(String::new, |blocked| {
            let appealed = blocked.appeal.as_ref().map(|appeal| appeal.at);
            format!(
                " blocked {} {:?} {appealed:?}",
                blocked.at, blocked.block.message
            )
        });
        etag_for(
            SITE_KIND,
            &self.id.to_string(),
            &format!(
                "{} {} {:?} {} {version:?} {:?}{hosting}{block}",
                self.visibility.as_str(),
                self.state.as_str(),
                self.expires_at,
                self.updated_at,
                self.password
            ),
        )
    }

    /// Whether the version on its way in is made, filled and published by one request: it is a text (ADR 0067), or the site is one and becomes
    /// a site with files (ADR 0071). Nobody else sends files into it or publishes it, and one that fails is dropped.
    #[must_use]
    pub fn has_whole_version(&self) -> bool {
        self.version
            .as_ref()
            .is_some_and(|version| version.text.is_some() || self.text.is_some())
    }

    /// What the owner says against the block; `None`: nothing, or it is not blocked.
    #[must_use]
    pub fn appeal(&self) -> Option<&Appeal> {
        self.blocked.as_ref()?.appeal.as_ref()
    }

    /// What a moderator wrote to the owner about the block; `None`: nothing, or it is not blocked.
    #[must_use]
    pub fn blocked_message(&self) -> Option<&str> {
        let blocked = self.blocked.as_ref()?;
        Some(blocked.block.message.as_str()).filter(|message| !message.is_empty())
    }

    /// Until when others cannot have the name when the site is deleted at `now`; `None`: everybody can
    /// have it at once.
    ///
    /// The site has to earn that ([`stuffcloud_core::zone::name_hold`]). Otherwise the hold goes on that the
    /// name had when its owner took it back. The name of a blocked site is always held, for its owner neither. It is too
    /// while reports about the site wait, which this does not say, because its owner would read here that there are some (ADR 0082).
    #[must_use]
    pub fn name_hold(&self, now: i64) -> Option<i64> {
        let earned = if self.blocked.is_some() {
            Some(held_until(now))
        } else if self.chosen {
            name_hold(self.first_published_at, now)
        } else {
            None
        };
        earned.max(self.name_held_until.filter(|until| *until > now))
    }
}

/// A name that is held for the last owner of a deleted site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldName {
    /// `<name>.<site base>`.
    pub address: String,
    /// When everybody can have it (Unix milliseconds).
    pub held_until: i64,
}

/// Why a write would strand a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stranding {
    /// The address of every site in the zone would change.
    SubLevel,
    /// The site is public and the zone would allow none.
    PublicSites,
    /// Its name would be reserved.
    ReservedName,
    /// Its address would be the site base of a zone, or above it.
    NestedZone,
    /// Its zone would be gone.
    ZoneDeleted,
    /// Its address is the one of the app, or above it.
    AppAddress,
    /// The service account it belongs to would be gone.
    AccountDeleted,
}

/// The part of a site that a refusal shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSite {
    /// The domain of its zone.
    pub zone: String,
    /// Its name.
    pub name: String,
    /// `<name>.<site base>`.
    pub address: String,
    /// Who may see it.
    pub visibility: Visibility,
}

/// A site that is in the way of a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AffectedSite {
    /// The site.
    pub site: ListedSite,
    /// What the write would do to it.
    pub reason: Stranding,
}

/// The sites that a refused write would strand. A site is there once for each reason.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StrandedSites {
    /// At most [`MAX_LISTED_SITES`] of them, by reason and address.
    pub sites: Vec<AffectedSite>,
    /// How many there are.
    pub total: usize,
}

impl StrandedSites {
    /// `None` when no site is affected.
    pub(crate) fn found(self) -> Option<Self> {
        (self.total > 0).then_some(self)
    }

    /// Adds the sites that meet `condition` on `s` (the site) and `z` (its zone).
    pub(crate) fn add<P: Params>(
        &mut self,
        conn: &Connection,
        reason: Stranding,
        condition: &str,
        values: P,
    ) -> Result<(), DbError> {
        let mut statement = conn.prepare(&format!(
            "{SELECT_SITE} WHERE {condition} ORDER BY z.site_base, s.name"
        ))?;
        let pictures_allowed = pictures_allowed(conn)?;
        for row in statement.query_map(values, raw)? {
            let site = row?.into_site(pictures_allowed)?;
            self.total = self.total.saturating_add(1);
            if self.sites.len() < MAX_LISTED_SITES {
                self.sites.push(AffectedSite {
                    site: ListedSite {
                        zone: site.zone,
                        name: site.name,
                        address: site.address,
                        visibility: site.visibility,
                    },
                    reason,
                });
            }
        }
        Ok(())
    }
}

/// Who wants to host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteHost<'a> {
    /// Nobody in particular.
    Anonymous,
    /// The browser session of an account.
    Session {
        /// The account.
        user_id: i64,
    },
    /// An API token.
    Token {
        /// The account of the token.
        user_id: i64,
        /// The scopes of the token.
        scopes: &'a Scopes,
    },
}

impl SiteHost<'_> {
    /// The account that a site made by this caller belongs to.
    #[must_use]
    pub const fn user_id(&self) -> Option<i64> {
        match self {
            Self::Anonymous => None,
            Self::Session { user_id } | Self::Token { user_id, .. } => Some(*user_id),
        }
    }
}

/// An account that changes a site of its own. Whoever has the key of a site without an account is none ([`SiteHolder`]): texts, archives,
/// passwords and the visibility take this type, so no key can come to them (ADR 0083).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteOwner<'a> {
    /// The browser session of an account.
    Session {
        /// The account.
        user_id: i64,
    },
    /// An API token.
    Token {
        /// The account of the token.
        user_id: i64,
        /// The scopes of the token.
        scopes: &'a Scopes,
    },
}

impl SiteOwner<'_> {
    /// The account.
    #[must_use]
    pub const fn user_id(&self) -> i64 {
        match self {
            Self::Session { user_id } | Self::Token { user_id, .. } => *user_id,
        }
    }
}

impl<'a> From<SiteOwner<'a>> for SiteHost<'a> {
    fn from(owner: SiteOwner<'a>) -> Self {
        match owner {
            SiteOwner::Session { user_id } => Self::Session { user_id },
            SiteOwner::Token { user_id, scopes } => Self::Token { user_id, scopes },
        }
    }
}

/// Whoever changes a site that is theirs: an account, or somebody with the key of a site that has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SiteHolder<'a> {
    /// An account.
    Account(SiteOwner<'a>),
    /// The key of this site (ADR 0083).
    Key(i64),
}

impl<'a> From<&SiteOwner<'a>> for SiteHolder<'a> {
    fn from(owner: &SiteOwner<'a>) -> Self {
        Self::Account(*owner)
    }
}

impl<'a> SiteHolder<'a> {
    /// The account, if it is one.
    #[must_use]
    pub const fn user_id(&self) -> Option<i64> {
        match self {
            Self::Account(owner) => Some(owner.user_id()),
            Self::Key(_) => None,
        }
    }

    /// The sites that are theirs.
    #[must_use]
    pub const fn whose(&self) -> Whose {
        match self {
            Self::Account(owner) => Whose::Account(owner.user_id()),
            Self::Key(site) => Whose::Keyed(*site),
        }
    }

    /// Whose rights to host count.
    pub(crate) fn host(&self) -> SiteHost<'a> {
        match self {
            Self::Account(owner) => (*owner).into(),
            Self::Key(_) => SiteHost::Anonymous,
        }
    }
}

/// Whose sites a call may touch. It is looked at in the transaction of the write: a site of somebody else is answered
/// like one that does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// Those of this account.
    Account(i64),
    /// This one, as long as it has no account: whoever says this has seen its key ([`crate::site_keys`]).
    Keyed(i64),
    /// Everybody's, also those of nobody. Whoever says this has checked that the caller may: an admin, the operator on
    /// the host, or the app itself.
    Everybody,
}

impl Whose {
    /// Whether the site is one of them.
    #[must_use]
    pub fn has(self, site: &Site) -> bool {
        match self {
            Self::Account(user_id) => site.owner_id == Some(user_id),
            Self::Keyed(id) => site.owner_id.is_none() && site.id == id,
            Self::Everybody => true,
        }
    }
}

/// The site a write is about: its id, which no other site ever gets, and what must be true of it.
#[derive(Debug, Clone, Copy)]
pub struct SiteTarget<'a> {
    /// The id.
    pub id: i64,
    /// Compared with [`Site::etag`] in the transaction of the write.
    pub preconditions: Option<&'a Preconditions>,
}

impl From<i64> for SiteTarget<'_> {
    fn from(id: i64) -> Self {
        Self {
            id,
            preconditions: None,
        }
    }
}

impl SiteTarget<'_> {
    /// Whether the write may go on with the site as it is.
    pub(crate) fn allows(&self, site: &Site) -> bool {
        self.preconditions.is_none_or(|preconditions| {
            preconditions.allow(EntityTag::strong(&site.etag()).ok().as_ref())
        })
    }
}

/// The name of a new site.
#[derive(Debug, Clone, Copy)]
pub enum SiteName<'a> {
    /// The one its owner chose.
    Chosen(&'a Subdomain),
    /// The first free one of these draws ([`Subdomain::from_random_bytes`]); the caller has the random
    /// source.
    Random(&'a [[u8; RANDOM_LEN]]),
}

/// A site to create.
#[derive(Debug, Clone, Copy)]
pub struct NewSite<'a> {
    /// The zone.
    pub zone: &'a Domain,
    /// The name.
    pub name: SiteName<'a>,
    /// Who may see it.
    pub visibility: Visibility,
    /// The host of the app address, whose way through the zone is reserved.
    pub app_host: &'a str,
}

/// Result of [`Database::create_site`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteCreation {
    /// The site exists now (or would, in a dry run).
    Created {
        /// The site.
        site: Box<Site>,
        /// What it may be.
        grant: HostingGrant,
    },
    /// There is no such zone.
    UnknownZone,
    /// The caller may not create such a site here.
    Refused(HostingDenial),
    /// Only an account chooses a name.
    ChoiceNeedsAccount,
    /// Nobody can have the name.
    NameReserved(ReservedBy),
    /// Another site has the name, or had it until a short time ago; which of the two is not said.
    NameTaken,
    /// The account may have this many names and has them already.
    TooManySites(u32),
    /// There are as many sites without an account as the settings group `anonymous-sites` allows.
    TooManyAnonymous(u32),
    /// None of the draws was free.
    NoFreeDraw,
}

/// The columns every read of a site selects.
const SELECT_SITE: &str = "SELECT s.id, z.dns_name, z.site_base, s.name, s.chosen, s.owner_id, s.visibility,
            s.created_at, s.updated_at, s.first_published_at, s.name_held_until, s.state, s.expires_at,
            s.grace_from, s.bytes, s.files, s.folders, d.draft, d.state = 'publishing', d.goes_online,
            d.bytes, d.files, d.folders, d.created_at, d.updated_at,
            d.sets_end, d.ends_at, s.password_version,
            EXISTS (SELECT 1 FROM instance_state i WHERE i.name = 'site_archive:' || d.draft),
            d.text, t.record, t.renderer, t.pictures, t.rewrite_failed_at, l.created_at,
            t.read_at, t.read_presumed, t.read_unknown,
            h.cause, h.lost_at, h.ends_at, h.over_after IS NOT NULL, b.blocked_at,
            b.note, b.message, b.appeal_note, b.block_content, b.appealed_at, b.appeal
     FROM sites s JOIN zones z ON z.id = s.zone_id LEFT JOIN site_drafts d ON d.site_id = s.id
          LEFT JOIN site_texts t ON t.site_id = s.id LEFT JOIN site_edit_links l ON l.site_id = s.id
          LEFT JOIN hosting_periods h ON h.site_id = s.id LEFT JOIN site_blocks b ON b.site_id = s.id";

struct RawSite {
    id: i64,
    zone: String,
    base: String,
    name: String,
    chosen: bool,
    owner_id: Option<i64>,
    visibility: String,
    created_at: i64,
    updated_at: i64,
    first_published_at: Option<i64>,
    name_held_until: Option<i64>,
    state: String,
    expires_at: Option<i64>,
    grace_from: Option<i64>,
    usage: SiteUsage,
    version: Option<SiteVersion>,
    password: Option<PasswordVersion>,
    /// The JSON of the text of the version.
    next_text: Option<String>,
    /// That of the published text, and the rest of [`SavedText`].
    text: Option<RawText>,
    edit_link_at: Option<i64>,
    hosting_lost: Option<HostingLoss>,
    blocked: Option<Box<Blocked>>,
}

struct RawText {
    record: String,
    page: PageForm,
    rewrite_failed_at: Option<i64>,
    read_at: Option<i64>,
    read_presumed: bool,
    read_unknown: bool,
}

/// The three numbers of a usage from the column `first` on. The table holds none below zero.
fn usage(row: &Row<'_>, first: usize) -> rusqlite::Result<SiteUsage> {
    let number = |offset: usize| -> rusqlite::Result<u64> {
        let stored: i64 = row.get(first.saturating_add(offset))?;
        Ok(u64::try_from(stored).unwrap_or_default())
    };
    Ok(SiteUsage {
        bytes: number(0)?,
        files: number(1)?,
        folders: number(2)?,
    })
}

fn version(row: &Row<'_>) -> rusqlite::Result<Option<SiteVersion>> {
    let Some(draft) = row.get(17)? else {
        return Ok(None);
    };
    let publishing: bool = row.get(18)?;
    Ok(Some(SiteVersion {
        draft,
        stage: if publishing {
            Version::Publishing {
                goes_online: row.get(19)?,
                end: row
                    .get::<_, bool>(25)?
                    .then(|| {
                        row.get(26)
                            .map(|at: Option<i64>| at.map_or(End::Never, End::At))
                    })
                    .transpose()?,
            }
        } else if row.get(28)? {
            Version::Filling
        } else {
            Version::Draft
        },
        usage: usage(row, 20)?,
        created_at: row.get(23)?,
        updated_at: row.get(24)?,
        text: None,
    }))
}

fn raw(row: &Row<'_>) -> rusqlite::Result<RawSite> {
    Ok(RawSite {
        id: row.get(0)?,
        zone: row.get(1)?,
        base: row.get(2)?,
        name: row.get(3)?,
        chosen: row.get(4)?,
        owner_id: row.get(5)?,
        visibility: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        first_published_at: row.get(9)?,
        name_held_until: row.get(10)?,
        state: row.get(11)?,
        expires_at: row.get(12)?,
        grace_from: row.get(13)?,
        usage: usage(row, 14)?,
        version: version(row)?,
        password: row.get::<_, Option<_>>(27)?.map(PasswordVersion),
        next_text: row.get(29)?,
        text: match row.get(30)? {
            Some(record) => Some(RawText {
                record,
                page: PageForm {
                    renderer: row.get(31)?,
                    pictures: row.get(32)?,
                },
                rewrite_failed_at: row.get(33)?,
                read_at: row.get(35)?,
                read_presumed: row.get(36)?,
                read_unknown: row.get(37)?,
            }),
            None => None,
        },
        edit_link_at: row.get(34)?,
        hosting_lost: loss_of(
            row.get::<_, Option<String>>(38)?.as_deref(),
            row.get(39)?,
            row.get(40)?,
            row.get(41)?,
        ),
        blocked: match row.get(42)? {
            Some(at) => Some(Box::new(Blocked {
                at,
                block: SiteBlock {
                    note: row.get(43)?,
                    message: row.get(44)?,
                    appeal_note: row.get(45)?,
                    block_content: row.get(46)?,
                },
                appeal: match row.get(47)? {
                    Some(at) => Some(Appeal {
                        at,
                        text: row.get(48)?,
                    }),
                    None => None,
                },
            })),
            None => None,
        },
    })
}

impl RawSite {
    /// The site to delete it, whatever cannot be read of it: with an unknown state it can have files in their place, and
    /// they have to go too.
    fn into_deletable(mut self) -> Result<Site, DbError> {
        if Visibility::parse(&self.visibility).is_err() {
            Visibility::Internal
                .as_str()
                .clone_into(&mut self.visibility);
        }
        if SiteState::parse(&self.state).is_err() {
            SiteState::Unpublished.as_str().clone_into(&mut self.state);
        }
        self.next_text = None;
        self.text = None;
        self.into_site(false)
    }

    /// `pictures_allowed`: whether the admin allows pictures in texts.
    fn into_site(self, pictures_allowed: bool) -> Result<Site, DbError> {
        let broken = || DbError::Corrupt("the text of a site cannot be read");
        let next = self
            .next_text
            .map(|text| NextText::parse(&text).ok_or_else(broken))
            .transpose()?;
        let text = self
            .text
            .map(|text| {
                let record = TextRecord::parse(&text.record).ok_or_else(broken)?;
                let once = record.once.map(|id| match text.read_at {
                    Some(at) => ReadOnce::Read {
                        at,
                        presumed: text.read_presumed,
                    },
                    None if text.read_unknown => ReadOnce::Unknown(id),
                    None => ReadOnce::Unread(id),
                });
                Ok::<_, DbError>(SavedText {
                    record,
                    once,
                    page: text.page,
                    shows_pictures: text.page.pictures && pictures_allowed,
                    rewrite_failed_at: text.rewrite_failed_at,
                })
            })
            .transpose()?;
        Ok(Site {
            id: self.id,
            address: site_address(&self.name, &self.base),
            zone: self.zone,
            name: self.name,
            chosen: self.chosen,
            owner_id: self.owner_id,
            visibility: Visibility::parse(&self.visibility)
                .map_err(|_unknown| DbError::Corrupt("a site has an unknown visibility"))?,
            created_at: self.created_at,
            updated_at: self.updated_at,
            first_published_at: self.first_published_at,
            name_held_until: self.name_held_until,
            state: SiteState::parse(&self.state)
                .map_err(|_unknown| DbError::Corrupt("a site has an unknown state"))?,
            expires_at: self.expires_at,
            grace_from: self.grace_from,
            usage: self.usage,
            version: self.version.map(|version| SiteVersion {
                text: next,
                ..version
            }),
            password: self.password,
            text,
            edit_link_at: self.edit_link_at,
            hosting_lost: self.hosting_lost,
            blocked: self.blocked,
        })
    }
}

fn read_site(conn: &Connection, zone: &Domain, name: &str) -> Result<Option<Site>, DbError> {
    let mut found = select(
        conn,
        "WHERE z.dns_name = ?1 AND s.name = ?2",
        params![zone.as_str(), name],
    )?;
    Ok(found.pop())
}

/// The site a write is about, or the answer when there is none for `whose` or its preconditions fail.
pub(crate) fn find(
    conn: &Connection,
    target: &SiteTarget<'_>,
    whose: Whose,
) -> Result<Result<Site, SiteStep>, DbError> {
    let site = select(conn, "WHERE s.id = ?1", [target.id])?
        .pop()
        .filter(|site| whose.has(site));
    Ok(match site {
        None => Err(SiteStep::NotFound),
        Some(site) if !target.allows(&site) => Err(SiteStep::PreconditionFailed),
        Some(site) => Ok(site),
    })
}

/// That a site is not there promises that it is not served; that a precondition failed promises nothing.
pub(crate) fn answers_unless_refused(step: &SiteStep, ctx: &WriteContext) {
    if matches!(step, SiteStep::Done(..) | SiteStep::NotFound) {
        answers_for_routes(ctx);
    }
}

/// The zone of a site.
pub(crate) fn zone_of(conn: &Connection, site: &Site) -> Result<StoredZone, DbError> {
    let domain = Domain::parse(&site.zone)
        .map_err(|_wrong| DbError::Corrupt("the key of a zone is no domain"))?;
    read_zone(conn, &domain)?.ok_or(DbError::Corrupt("a site has no zone"))
}

/// As [`select`], and leaves out the rows that this build cannot read instead of failing for all: their ids are the second
/// part.
pub(crate) fn select_readable<P: Params>(
    conn: &Connection,
    condition: &str,
    values: P,
) -> Result<(Vec<Site>, Vec<i64>), DbError> {
    let mut statement = conn.prepare(&format!("{SELECT_SITE} {condition}"))?;
    let rows: Vec<RawSite> = statement
        .query_map(values, raw)?
        .collect::<Result<_, _>>()?;
    let pictures_allowed = pictures_allowed(conn)?;
    let (mut sites, mut unreadable) = (Vec::new(), Vec::new());
    for row in rows {
        let id = row.id;
        match row.into_site(pictures_allowed) {
            Ok(site) => sites.push(site),
            Err(_corrupt) => unreadable.push(id),
        }
    }
    Ok((sites, unreadable))
}

/// The sites that `condition` finds on `s` (the site), `z` (its zone) and `d` (its new version).
pub(crate) fn select<P: Params>(
    conn: &Connection,
    condition: &str,
    values: P,
) -> Result<Vec<Site>, DbError> {
    let mut statement = conn.prepare(&format!("{SELECT_SITE} {condition}"))?;
    let rows: Vec<RawSite> = statement
        .query_map(values, raw)?
        .collect::<Result<_, _>>()?;
    let pictures_allowed = pictures_allowed(conn)?;
    rows.into_iter()
        .map(|row| row.into_site(pictures_allowed))
        .collect()
}

/// A settings group as stored, the defaults when it was never written. What breaks only a rule still
/// counts, as `GET` shows it: a stricter release must not forget the rest of a list.
fn group<T: Default + Writable>(
    conn: &Connection,
    name: &str,
    broken: &'static str,
) -> Result<T, DbError> {
    store::read(conn, "settings", name)?.map_or_else(
        || Ok(T::default()),
        |stored| parse_stored(&stored.body).ok_or(DbError::Corrupt(broken)),
    )
}

/// The instance-wide reserved names.
fn instance_names(conn: &Connection) -> Result<ReservedNames, DbError> {
    group(
        conn,
        ReservedNames::GROUP,
        "the settings group reserved-names cannot be read",
    )
}

/// How much an account may have that has no limits of its own; [`quotas_of`] knows those too.
pub(crate) fn quotas(conn: &Connection) -> Result<Quotas, DbError> {
    group(
        conn,
        Quotas::GROUP,
        "the settings group quotas cannot be read",
    )
}

/// How many names an account takes up at `now`: its sites, and the held names, besides `except`, the
/// site base and the name it is about to take. A name counts too that is held for nobody because reports about its site wait: otherwise somebody
/// could report sites of their own and delete them, to keep as many names from others as they like (ADR 0084). A held name whose site base no zone has any more does not
/// count: nobody could see it on a list or release it (#477).
pub(crate) fn names_of(
    conn: &Connection,
    user_id: i64,
    except: Option<(&str, &str)>,
    now: i64,
) -> Result<u32, DbError> {
    Ok(conn.query_row(
        "SELECT (SELECT count(*) FROM sites WHERE owner_id = ?1)
              + (SELECT count(*) FROM site_name_holds
                 WHERE (owner_id = ?1 OR case_id IN (
                           SELECT id FROM report_cases WHERE owner_id = ?1 AND handled_at IS NULL))
                   AND held_until > ?2
                   AND EXISTS (SELECT 1 FROM zones WHERE zones.site_base = site_name_holds.site_base)
                   AND (?3 IS NULL OR NOT (site_base = ?3 AND name = ?4)))",
        params![
            user_id,
            now,
            except.map(|(base, _name)| base),
            except.map(|(_base, name)| name)
        ],
        |row| row.get(0),
    )?)
}

/// How many places the sites without an account take up at `now`: the sites, the names that are held after one of them, as with
/// [`names_of`], and the deleted ones that an open case is about. Otherwise somebody could make a site, report it, delete it and begin again,
/// and fill the list of the moderators. A name with a case counts once.
fn anonymous_names(conn: &Connection, now: i64) -> Result<u32, DbError> {
    Ok(conn.query_row(
        "SELECT (SELECT count(*) FROM sites WHERE owner_id IS NULL)
              + (SELECT count(*) FROM (
                     SELECT name || '.' || site_base FROM site_name_holds
                     WHERE anonymous = 1 AND held_until > ?1
                       AND EXISTS (SELECT 1 FROM zones WHERE zones.site_base = site_name_holds.site_base)
                     UNION
                     SELECT address FROM report_cases
                     WHERE owner_id IS NULL AND handled_at IS NULL
                       AND NOT EXISTS (SELECT 1 FROM sites WHERE sites.id = report_cases.site_id)))",
        [now],
        |row| row.get(0),
    )?)
}

/// How long sites live.
pub(crate) fn lifetimes(conn: &Connection) -> Result<Lifetimes, DbError> {
    group(
        conn,
        Lifetimes::GROUP,
        "the settings group lifetimes cannot be read",
    )
}

/// What a text can be.
pub(crate) fn text_settings(conn: &Connection) -> Result<TextSettings, DbError> {
    group(
        conn,
        TextSettings::GROUP,
        "the settings group texts cannot be read",
    )
}

/// What sites without an account may have.
pub(crate) fn anonymous_sites(conn: &Connection) -> Result<AnonymousSites, DbError> {
    group(
        conn,
        AnonymousSites::GROUP,
        "the settings group anonymous-sites cannot be read",
    )
}

/// How many entries the blocklist can have.
pub(crate) fn blocklist_limits(conn: &Connection) -> Result<BlocklistLimits, DbError> {
    group(
        conn,
        BlocklistLimits::GROUP,
        "the settings group blocklist cannot be read",
    )
}

/// What archives may take.
pub(crate) fn archive_settings(conn: &Connection) -> Result<ArchiveSettings, DbError> {
    group(
        conn,
        ArchiveSettings::GROUP,
        "the settings group archives cannot be read",
    )
}

/// Adds the sites whose name is one of `names`: of the zone `zone_id`, or of all zones.
pub(crate) fn add_named(
    conn: &Connection,
    found: &mut StrandedSites,
    names: &ReservedNames,
    zone_id: Option<i64>,
) -> Result<(), DbError> {
    found.add(
        conn,
        Stranding::ReservedName,
        "s.name IN (SELECT value FROM json_each(?1, '$.names')) AND (?2 IS NULL OR z.id = ?2)",
        params![canonical(names), zone_id],
    )
}

/// The sites that a write of the settings group `reserved-names` would strand; `None` for every other
/// resource.
pub(crate) fn stranded_by_group(
    conn: &Connection,
    kind: &str,
    key: &str,
    body: &str,
) -> Result<Option<StrandedSites>, DbError> {
    if (kind, key) != ("settings", ReservedNames::GROUP) {
        return Ok(None);
    }
    let Ok(names) = parse_writable::<ReservedNames>(body.as_bytes()) else {
        return Ok(None);
    };
    let mut found = StrandedSites::default();
    add_named(conn, &mut found, &names, None)?;
    Ok(found.found())
}

/// Adds the sites that are `address` or above it, one at most in each zone.
pub(crate) fn add_towards(
    conn: &Connection,
    found: &mut StrandedSites,
    reason: Stranding,
    address: &str,
) -> Result<(), DbError> {
    for base in site_bases(conn)? {
        if let Some(label) = label_towards(&base, address) {
            found.add(
                conn,
                reason,
                "z.site_base = ?1 AND s.name = ?2",
                params![base, label],
            )?;
        }
    }
    Ok(())
}

/// What `host` may do in `zone`, with its account as stored now.
pub(crate) fn decide(
    conn: &Connection,
    zone: &StoredZone,
    host: &SiteHost<'_>,
    visibility: Visibility,
) -> Result<Result<HostingGrant, HostingDenial>, DbError> {
    let policy = zone.zone.policy();
    let Some(user_id) = host.user_id() else {
        return Ok(may_host(&Subject::Anonymous, &policy, visibility));
    };
    let user = read_user(conn, user_id)?.ok_or(DbError::UnknownUser(user_id))?;
    if is_disabled(conn, user_id)? {
        return Err(DbError::AccountDisabled(user_id));
    }
    let account = Account {
        login: &user.login,
        kind: user.kind,
        role: user.role,
    };
    let subject = match host {
        SiteHost::Token { scopes, .. } => Subject::Token {
            owner: account,
            scopes,
        },
        SiteHost::Anonymous | SiteHost::Session { .. } => Subject::Session(account),
    };
    Ok(may_host(&subject, &policy, visibility))
}

/// Why `name` is not free for the account `user_id` in the zone; `None` when it is.
fn obstacle(
    conn: &Connection,
    zone: &StoredZone,
    name: &Subdomain,
    layers: (&ReservedNames, &[stuffcloud_core::zone::DerivedName]),
    user_id: Option<i64>,
    now: i64,
) -> Result<Option<SiteCreation>, DbError> {
    if let Some(layer) = reserved_by(name, layers.0, &zone.zone, layers.1) {
        return Ok(Some(SiteCreation::NameReserved(layer)));
    }
    if read_site(conn, &zone.domain, name.as_str())?.is_some() {
        return Ok(Some(SiteCreation::NameTaken));
    }
    // A name without an owner is held against everybody, an anonymous caller too. So is one whose files are not gone.
    let held: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM site_name_holds
             WHERE site_base = ?1 AND name = ?2 AND held_until > ?3
               AND (owner_id IS NULL OR owner_id IS NOT ?4))
             OR EXISTS (SELECT 1 FROM site_removals WHERE site_base = ?1 AND name = ?2)",
        params![zone.site_base(), name.as_str(), now, user_id],
        |row| row.get(0),
    )?;
    Ok(held.then_some(SiteCreation::NameTaken))
}

/// Creates a site in a transaction that the caller ends.
pub(crate) fn create_in(
    tx: &Transaction<'_>,
    new: &NewSite<'_>,
    host: &SiteHost<'_>,
    ctx: &WriteContext,
) -> Result<SiteCreation, DbError> {
    let Some(zone) = read_zone(tx, new.zone)? else {
        return Ok(SiteCreation::UnknownZone);
    };
    let grant = match decide(tx, &zone, host, new.visibility)? {
        Ok(grant) => grant,
        Err(denial) => return Ok(SiteCreation::Refused(denial)),
    };
    let user_id = host.user_id();
    let instance = instance_names(tx)?;
    let bases = site_bases(tx)?;
    let former = former_hosts(tx, new.app_host, ctx.now)?;
    let derived = derived_names(
        &zone.site_base(),
        new.app_host,
        former.iter().map(String::as_str),
        bases.iter().map(String::as_str),
    );
    let layers = (&instance, derived.as_slice());
    let (name, chosen) = match new.name {
        SiteName::Chosen(_) if user_id.is_none() => {
            return Ok(SiteCreation::ChoiceNeedsAccount);
        }
        SiteName::Chosen(name) => {
            if let Some(refusal) = obstacle(tx, &zone, name, layers, user_id, ctx.now)? {
                return Ok(refusal);
            }
            (name.clone(), true)
        }
        SiteName::Random(draws) => {
            let mut free = None;
            for name in draws
                .iter()
                .filter_map(|bytes| Subdomain::from_random_bytes(bytes).ok())
            {
                if obstacle(tx, &zone, &name, layers, user_id, ctx.now)?.is_none() {
                    free = Some(name);
                    break;
                }
            }
            let Some(name) = free else {
                return Ok(SiteCreation::NoFreeDraw);
            };
            (name, false)
        }
    };
    let base = zone.site_base();
    if let Some(user_id) = user_id {
        let most = quotas_of(tx, user_id)?.sites_per_account;
        if names_of(tx, user_id, Some((&base, name.as_str())), ctx.now)? >= most {
            return Ok(SiteCreation::TooManySites(most));
        }
    } else {
        let most = anonymous_sites(tx)?.sites;
        if anonymous_names(tx, ctx.now)? >= most {
            return Ok(SiteCreation::TooManyAnonymous(most));
        }
    }
    // The site takes the hold over. One that is over is of no use to it, whoever had it.
    let name_held_until: Option<i64> = tx
        .query_row(
            "DELETE FROM site_name_holds WHERE site_base = ?1 AND name = ?2 RETURNING held_until",
            params![base, name.as_str()],
            |row| row.get(0),
        )
        .optional()?
        .filter(|until| *until > ctx.now);
    let _rows = tx.execute(
        "INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at,
                            name_held_until)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
        params![
            zone.stored.id,
            name.as_str(),
            chosen,
            user_id,
            new.visibility.as_str(),
            ctx.now,
            name_held_until
        ],
    )?;
    let site = select(tx, "WHERE s.id = ?1", [tx.last_insert_rowid()])?
        .pop()
        .ok_or(DbError::Corrupt("a site is gone after its creation"))?;
    audit(
        tx,
        ctx,
        Change::Created.as_str(),
        SITE_KIND,
        &site.id.to_string(),
    )?;
    Ok(SiteCreation::Created {
        site: Box::new(site),
        grant,
    })
}

/// How a name is held when its site is deleted.
struct Hold {
    until: i64,
    /// For whom; `None`: for nobody.
    owner_id: Option<i64>,
    /// Only because this case waits for a moderator.
    case: Option<i64>,
    /// Until when it would be held for the owner without that case.
    else_until: Option<i64>,
}

/// How the name of a site is held that is deleted at `now`.
///
/// Nobody gets the name of a site that is blocked or that open reports are about, whatever its age: whoever deletes such a site and makes it
/// again would get rid of the block, or of the decision (ADR 0082). What open reports hold ends with them ([`settle_hold`]).
fn hold_after(site: &Site, case: Option<i64>, now: i64) -> Option<Hold> {
    let own = site.name_hold(now);
    if site.blocked.is_some() || case.is_some() {
        let waits = case.filter(|_case| site.blocked.is_none());
        return Some(Hold {
            until: own.unwrap_or(i64::MIN).max(held_until(now)),
            owner_id: None,
            case: waits,
            else_until: own.filter(|_until| waits.is_some()),
        });
    }
    own.map(|until| Hold {
        until,
        owner_id: site.owner_id,
        case: None,
        else_until: None,
    })
}

/// A moderator has decided about reports whose site was deleted meanwhile. Was it `judged`, its name stays held for nobody, as long from now as that of
/// a site that is taken down and deleted now. Otherwise the owner gets it back as if there had been no reports, or everybody.
pub(crate) fn settle_hold(
    tx: &Transaction<'_>,
    case: i64,
    judged: bool,
    now: i64,
) -> Result<(), DbError> {
    if judged {
        let _rows = tx.execute(
            "UPDATE site_name_holds SET case_id = NULL, else_until = NULL, held_until = max(held_until, ?2)
             WHERE case_id = ?1",
            [case, held_until(now)],
        )?;
        return Ok(());
    }
    let freed = tx.execute(
        "DELETE FROM site_name_holds WHERE case_id = ?1 AND (else_until IS NULL OR else_until <= ?2)",
        [case, now],
    )?;
    if freed > 0 {
        count_traces(tx)?;
    }
    let _rows = tx.execute(
        "UPDATE site_name_holds
         SET owner_id = (SELECT owner_id FROM report_cases WHERE id = ?1), held_until = else_until,
             case_id = NULL, else_until = NULL
         WHERE case_id = ?1",
        [case],
    )?;
    Ok(())
}

/// Deletes a site; its name is held as [`hold_after`] says. The files it may have are
/// written down to be removed. Every deletion comes here.
pub(crate) fn delete_in(
    tx: &Transaction<'_>,
    site: &Site,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    let case = open_case_of(tx, site.id)?;
    if let Some(hold) = hold_after(site, case, ctx.now) {
        let _rows = tx.execute(
            "INSERT INTO site_name_holds (site_base, name, owner_id, held_until, case_id, else_until, anonymous)
             SELECT z.site_base, s.name, ?3, ?2, ?4, ?5, s.owner_id IS NULL
             FROM sites s JOIN zones z ON z.id = s.zone_id WHERE s.id = ?1
             ON CONFLICT (site_base, name) DO UPDATE
             SET owner_id = excluded.owner_id, held_until = excluded.held_until,
                 case_id = excluded.case_id, else_until = excluded.else_until, anonymous = excluded.anonymous",
            params![
                site.id,
                hold.until,
                hold.owner_id,
                hold.case,
                hold.else_until
            ],
        )?;
    }
    if case.is_some() && site.life().leaves().site {
        // Its files go. What is needed of them to keep them from coming back is read before.
        judge(tx, site, case, "")?;
    }
    remove_files(tx, site, site.life().leaves().site, ctx.now)?;
    let _rows = tx.execute("DELETE FROM sites WHERE id = ?1", [site.id])?;
    audit(
        tx,
        ctx,
        Change::Deleted.as_str(),
        SITE_KIND,
        &site.id.to_string(),
    )
}

/// Writes down that the files of the draft of a site, if it has one, and with `in_place` those under its name have to go.
/// The version is none of the site any more.
pub(crate) fn remove_files(
    tx: &Transaction<'_>,
    site: &Site,
    in_place: bool,
    now: i64,
) -> Result<(), DbError> {
    let draft = site.version.as_ref().map(|version| &version.draft);
    if in_place || draft.is_some() {
        let _rows = tx.execute(
            "INSERT INTO site_removals (site_base, name, draft, owner_id, requested_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                in_place.then(|| site.site_base()),
                in_place.then_some(&site.name),
                draft,
                site.owner_id,
                now
            ],
        )?;
    }
    if let Some(draft) = draft {
        unmark_filling(tx, draft)?;
    }
    let _rows = tx.execute("DELETE FROM site_drafts WHERE site_id = ?1", [site.id])?;
    Ok(())
}

/// The names in `instance_state` that say of a draft that an archive is unpacked into it ([`Version::Filling`]) begin like this; its
/// id follows. A mark is written in the transaction that makes the version, and goes with it or with the end of the archive. So one that is there
/// when the app starts is of an archive that was cut off.
pub(crate) const FILLING_MARK: &str = "site_archive:";

/// Notes that an archive is unpacked into a draft.
pub(crate) fn mark_filling(tx: &Transaction<'_>, draft: &str) -> Result<(), DbError> {
    let _rows = tx.execute(
        "INSERT INTO instance_state (name, value) VALUES (?1 || ?2, '1')",
        [FILLING_MARK, draft],
    )?;
    Ok(())
}

/// Notes that no archive is unpacked into a draft any more.
pub(crate) fn unmark_filling(tx: &Transaction<'_>, draft: &str) -> Result<(), DbError> {
    let _rows = tx.execute(
        "DELETE FROM instance_state WHERE name = ?1 || ?2",
        [FILLING_MARK, draft],
    )?;
    Ok(())
}

/// An audit row about a site with a value before and after.
pub(crate) fn audit_site(
    tx: &Transaction<'_>,
    ctx: &WriteContext,
    action: &str,
    id: i64,
    (before, after): (&str, &str),
) -> Result<(), DbError> {
    let _rows = tx.execute(
        "INSERT INTO audit_log (at, actor, action, kind, key, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            ctx.now,
            ctx.actor,
            action,
            SITE_KIND,
            id.to_string(),
            before,
            after
        ],
    )?;
    Ok(())
}

/// The sites of a service account that is to be deleted; `None` when it has none. Programs often
/// publish sites that go on without them, so they stop the deletion instead of going with it (SF50,
/// ADR 0052).
pub(crate) fn stranded_by_account(
    conn: &Connection,
    user_id: i64,
) -> Result<Option<StrandedSites>, DbError> {
    let mut found = StrandedSites::default();
    found.add(
        conn,
        Stranding::AccountDeleted,
        "s.owner_id = ?1",
        [user_id],
    )?;
    Ok(found.found())
}

/// Deletes every site of a person who is about to go. When it is gone, the holds of its chosen names
/// have no owner and stop everybody until they end. Returns how many names [`Site::name_hold`] keeps.
pub(crate) fn delete_sites_of(
    tx: &Transaction<'_>,
    user_id: i64,
    ctx: &WriteContext,
) -> Result<usize, DbError> {
    let mut statement = tx.prepare(&format!(
        "{SELECT_SITE} WHERE s.owner_id = ?1 ORDER BY s.id"
    ))?;
    let rows: Vec<RawSite> = statement
        .query_map([user_id], raw)?
        .collect::<Result<_, _>>()?;
    // One that cannot be read must not keep somebody from leaving.
    let mut held = 0_usize;
    for row in rows {
        let site = row.into_deletable()?;
        if site.name_hold(ctx.now).is_some() {
            held = held.saturating_add(1);
        }
        delete_in(tx, &site, ctx)?;
    }
    Ok(held)
}

/// The sites of an account, and the ids of those that cannot be read.
pub(crate) fn sites_of(conn: &Connection, user_id: i64) -> Result<(Vec<Site>, Vec<i64>), DbError> {
    select_readable(conn, "WHERE s.owner_id = ?1 ORDER BY s.id", [user_id])
}

/// Whether files wait to be deleted that are or were an account's: those of deleted sites, and dropped versions.
pub(crate) fn files_wait_of(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM site_removals WHERE owner_id = ?1)",
        [user_id],
        |row| row.get(0),
    )?)
}

/// The names that are held for an account at `now`.
pub(crate) fn names_held_for(
    conn: &Connection,
    user_id: i64,
    now: i64,
) -> Result<Vec<HeldName>, DbError> {
    let mut statement = conn.prepare(
        "SELECT name, site_base, held_until FROM site_name_holds
         WHERE owner_id = ?1 AND held_until > ?2 ORDER BY site_base, name",
    )?;
    let rows = statement.query_map(params![user_id, now], |row| {
        let (name, base): (String, String) = (row.get(0)?, row.get(1)?);
        Ok(HeldName {
            address: site_address(&name, &base),
            held_until: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Database {
    /// Whether `host` may have a site with `visibility` in the zone, and what the site may be; `None`
    /// when there is no such zone.
    ///
    /// # Errors
    ///
    /// [`DbError::UnknownUser`], [`DbError::AccountDisabled`], [`DbError::Sqlite`],
    /// [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn may_host(
        &self,
        zone: &Domain,
        host: &SiteHost<'_>,
        visibility: Visibility,
    ) -> Result<Option<Result<HostingGrant, HostingDenial>>, DbError> {
        let conn = self.lock()?;
        read_zone(&conn, zone)?
            .map(|zone| decide(&conn, &zone, host, visibility))
            .transpose()
    }

    /// Creates a site for `host`: a name without content, which nobody is served.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn create_site(
        &self,
        new: &NewSite<'_>,
        host: &SiteHost<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteCreation, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let creation = create_in(&tx, new, host, ctx)?;
        if matches!(creation, SiteCreation::Created { .. }) {
            finish(tx, ctx.dry_run)?;
        }
        Ok(creation)
    }

    /// Changes who may see a site of `owner`. To make it public, the caller must be allowed to have a
    /// public site there now; to make it internal, owning it is enough, also in a disabled zone.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn change_visibility<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        owner: &SiteOwner<'_>,
        visibility: Visibility,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, Whose::Account(owner.user_id()))? {
            Ok(site) => site,
            Err(refused) => {
                answers_unless_refused(&refused, ctx);
                return Ok(refused);
            }
        };
        if visibility == Visibility::Public {
            let zone = zone_of(&tx, &site)?;
            if let Err(denial) = decide(&tx, &zone, &SiteHost::from(*owner), visibility)? {
                return Ok(SiteStep::Denied(denial));
            }
        }
        if site.visibility == visibility {
            answers_for_routes(ctx);
            return Ok(SiteStep::Done(Change::Unchanged, Box::new(site)));
        }
        let _rows = tx.execute(
            "UPDATE sites SET visibility = ?1, updated_at = ?2 WHERE id = ?3",
            params![visibility.as_str(), ctx.now, site.id],
        )?;
        audit_site(
            &tx,
            ctx,
            Change::Updated.as_str(),
            site.id,
            (site.visibility.as_str(), visibility.as_str()),
        )?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        let site = Site {
            visibility,
            updated_at: ctx.now,
            ..site
        };
        Ok(SiteStep::Done(Change::Updated, Box::new(site)))
    }

    /// Deletes a site; the answer has it as it was ([`Change::Deleted`]). The name stays with its owner until
    /// [`Site::name_hold`], and nobody gets it before the files are gone ([`Database::site_removals`]).
    ///
    /// It goes by the id and not by the name: a name can have passed to somebody else since the caller looked at it.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn delete_site<'t>(
        &self,
        target: impl Into<SiteTarget<'t>>,
        whose: Whose,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let target = target.into();
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let site = match find(&tx, &target, whose)? {
            Ok(site) => site,
            Err(refused) => {
                answers_unless_refused(&refused, ctx);
                return Ok(refused);
            }
        };
        delete_in(&tx, &site, ctx)?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(SiteStep::Done(Change::Deleted, Box::new(site)))
    }

    /// Deletes a site whose row cannot be read, which [`Database::delete_site`] refuses; the answer has it with what could be
    /// read. [`SiteStep::NotFound`]: there is no such row, or it can be read. It has no entity tag, so a precondition that names
    /// one fails.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn delete_unreadable_site(
        &self,
        target: SiteTarget<'_>,
        ctx: &WriteContext,
    ) -> Result<SiteStep, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (_readable, unreadable) = select_readable(&tx, "WHERE s.id = ?1", [target.id])?;
        if unreadable.is_empty() {
            return Ok(SiteStep::NotFound);
        }
        if !target.preconditions.is_none_or(|them| them.allow(None)) {
            return Ok(SiteStep::PreconditionFailed);
        }
        let row = tx.query_row(&format!("{SELECT_SITE} WHERE s.id = ?1"), [target.id], raw)?;
        let site = row.into_deletable()?;
        delete_in(&tx, &site, ctx)?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(SiteStep::Done(Change::Deleted, Box::new(site)))
    }

    /// The site with this name now, if it is one of `whose`.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn site(
        &self,
        zone: &Domain,
        name: &Subdomain,
        whose: Whose,
    ) -> Result<Option<Site>, DbError> {
        Ok(read_site(&*self.lock()?, zone, name.as_str())?.filter(|site| whose.has(site)))
    }

    /// The sites that are the address of the app or above it: with one of them the app must not start.
    /// `None` when there is none, as always unless the app got a new address.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn sites_at_app_address(&self, app_host: &str) -> Result<Option<StrandedSites>, DbError> {
        let conn = self.lock()?;
        let mut found = StrandedSites::default();
        add_towards(&conn, &mut found, Stranding::AppAddress, app_host)?;
        Ok(found.found())
    }

    /// What is wrong with the settings that decide about sites, a sentence for each group that cannot be read. While
    /// there is one, no site is created, with `lifetimes` none gets an end or is deleted after it, with `texts` no text is
    /// stored and none shows pictures, with `archives` no archive is taken, or with
    /// `anonymous-sites` none is made or filled without an account, until an admin replaces it, which works all the same.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn broken_site_settings(&self) -> Result<Vec<&'static str>, DbError> {
        let conn = self.lock()?;
        let groups = [
            instance_names(&conn).map(|_names| ()),
            quotas(&conn).map(|_quotas| ()),
            lifetimes(&conn).map(|_lifetimes| ()),
            text_settings(&conn).map(|_settings| ()),
            archive_settings(&conn).map(|_settings| ()),
            anonymous_sites(&conn).map(|_settings| ()),
            blocklist_limits(&conn).map(|_limits| ()),
        ];
        let mut broken = Vec::new();
        for group in groups {
            match group {
                Err(DbError::Corrupt(what)) => broken.push(what),
                other => other?,
            }
        }
        Ok(broken)
    }

    /// Forgets the holds of names and of former addresses of the app that have ended at `now`; returns
    /// how many. What the file still has of a name without an owner goes with [`Database::remove_traces`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_ended_name_holds(&self, now: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let nobodys = tx.execute(
            "DELETE FROM site_name_holds WHERE held_until <= ?1 AND owner_id IS NULL",
            [now],
        )?;
        if nobodys > 0 {
            count_traces(&tx)?;
        }
        let ended = tx.execute("DELETE FROM site_name_holds WHERE held_until <= ?1", [now])?;
        let former = tx.execute("DELETE FROM app_addresses WHERE held_until <= ?1", [now])?;
        tx.commit()?;
        Ok(nobodys.saturating_add(ended).saturating_add(former))
    }
}

#[cfg(test)]
#[path = "sites_tests.rs"]
mod tests;
