//! What is known of sites so far (H-02, ADR 0047): who has which name in which zone, and with which
//! visibility. The site lifecycle (H-05, #49) adds content, states and expiry.
//!
//! - Whether somebody may create a site or make one public is decided by
//!   [`stuffcloud_core::hosting::may_host`] with the zone and the account as they are stored, inside the
//!   transaction of the write.
//! - A name is refused when a layer reserves it ([`stuffcloud_core::zone::reserved_by`]), when a site has
//!   it, or while it is held for the last owner of a deleted site. The last two are one answer: that
//!   somebody deleted a site lately is nobody's business (#457).
//! - The chosen name of a deleted site is held only when the site was published at least a day before
//!   ([`Site::name_hold`], ADR 0055). [`Database::note_published`] notes the first time.
//! - An account has at most [`Quotas::sites_per_account`] names, or what its own limit says ([`crate::account_limits`]): its
//!   sites and what is held for it below the site base of a zone.
//!   Without the second half, making and deleting sites in turn would block names without an end.
//! - A stored settings group that cannot be read stops new sites with an error and never counts as
//!   the defaults, which would free every name it reserves.
//! - A write elsewhere that would strand sites is refused with the list of them ([`StrandedSites`]).

use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, params};
use stuffcloud_core::body::{Writable, canonical, parse_stored, parse_writable};
use stuffcloud_core::hosting::{HostingDenial, HostingGrant, Visibility, may_host};
use stuffcloud_core::policy::{Account, Subject};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::settings::{Quotas, ReservedNames};
use stuffcloud_core::subdomain::{RANDOM_LEN, Subdomain};
use stuffcloud_core::zone::{
    Domain, ReservedBy, derived_names, label_towards, name_hold, reserved_by, site_address,
};

use crate::account_limits::own_limits;
use crate::admin_accounts::is_disabled;
use crate::app_addresses::former_hosts;
use crate::auth::read_user;
use crate::routes::answers_for_routes;
use crate::store::{self, Change, WriteContext, audit, finish};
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
    /// the content, the visibility, the zone or the account.
    pub first_published_at: Option<i64>,
    /// Until when the name was held for the owner when the site was made; `None`: it was not.
    pub name_held_until: Option<i64>,
}

impl Site {
    /// Until when the name stays with the owner when the site is deleted at `now`; `None`: everybody can
    /// have it at once.
    ///
    /// The site has to earn that ([`stuffcloud_core::zone::name_hold`]). Otherwise the hold goes on that the
    /// name had when its owner took it back.
    #[must_use]
    pub fn name_hold(&self, now: i64) -> Option<i64> {
        let earned = if self.chosen {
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
        for row in statement.query_map(values, raw)? {
            let site = row?.into_site()?;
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
        site: Site,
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
    /// None of the draws was free.
    NoFreeDraw,
}

/// Result of [`Database::change_visibility`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisibilityChange {
    /// `Updated` or `Unchanged`, and the site after it.
    Done(Change, Site),
    /// The caller owns no such site.
    NotFound,
    /// The caller may not have a public site here.
    Refused(HostingDenial),
}

/// The columns every read of a site selects.
const SELECT_SITE: &str =
    "SELECT s.id, z.dns_name, z.site_base, s.name, s.chosen, s.owner_id, s.visibility,
            s.created_at, s.updated_at, s.first_published_at, s.name_held_until
     FROM sites s JOIN zones z ON z.id = s.zone_id";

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
    })
}

impl RawSite {
    fn into_site(self) -> Result<Site, DbError> {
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
        })
    }
}

fn read_site(conn: &Connection, zone: &Domain, name: &str) -> Result<Option<Site>, DbError> {
    conn.query_row(
        &format!("{SELECT_SITE} WHERE z.dns_name = ?1 AND s.name = ?2"),
        params![zone.as_str(), name],
        raw,
    )
    .optional()?
    .map(RawSite::into_site)
    .transpose()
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

/// How much an account may have.
pub(crate) fn quotas(conn: &Connection) -> Result<Quotas, DbError> {
    group(
        conn,
        Quotas::GROUP,
        "the settings group quotas cannot be read",
    )
}

/// How many names an account takes up at `now`: its sites, and the held names, besides `except`, the
/// site base and the name it is about to take. A held name whose site base no zone has any more does not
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
                 WHERE owner_id = ?1 AND held_until > ?2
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
fn decide(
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
    // A name without an owner is held against everybody, an anonymous caller too.
    let held: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM site_name_holds
             WHERE site_base = ?1 AND name = ?2 AND held_until > ?3
               AND (owner_id IS NULL OR owner_id IS NOT ?4))",
        params![zone.site_base(), name.as_str(), now, user_id],
        |row| row.get(0),
    )?;
    Ok(held.then_some(SiteCreation::NameTaken))
}

/// Deletes a site; its name is held for the owner when [`Site::name_hold`] says so.
fn delete_in(tx: &Transaction<'_>, site: &Site, ctx: &WriteContext) -> Result<(), DbError> {
    if let Some(until) = site.name_hold(ctx.now) {
        let _rows = tx.execute(
            "INSERT INTO site_name_holds (site_base, name, owner_id, held_until)
             SELECT z.site_base, s.name, s.owner_id, ?2
             FROM sites s JOIN zones z ON z.id = s.zone_id WHERE s.id = ?1
             ON CONFLICT (site_base, name) DO UPDATE
             SET owner_id = excluded.owner_id, held_until = excluded.held_until",
            params![site.id, until],
        )?;
    }
    let _rows = tx.execute("DELETE FROM sites WHERE id = ?1", [site.id])?;
    audit(
        tx,
        ctx,
        Change::Deleted.as_str(),
        SITE_KIND,
        &site.id.to_string(),
    )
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
/// have no owner and stop everybody until they end.
pub(crate) fn delete_sites_of(
    tx: &Transaction<'_>,
    user_id: i64,
    ctx: &WriteContext,
) -> Result<(), DbError> {
    for site in sites_of(tx, user_id)? {
        delete_in(tx, &site, ctx)?;
    }
    Ok(())
}

/// The sites of an account.
pub(crate) fn sites_of(conn: &Connection, user_id: i64) -> Result<Vec<Site>, DbError> {
    let mut statement = conn.prepare(&format!(
        "{SELECT_SITE} WHERE s.owner_id = ?1 ORDER BY s.id"
    ))?;
    let rows: Vec<RawSite> = statement
        .query_map([user_id], raw)?
        .collect::<Result<_, _>>()?;
    rows.into_iter().map(RawSite::into_site).collect()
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

    /// Creates a site for `host`.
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
        let Some(zone) = read_zone(&tx, new.zone)? else {
            return Ok(SiteCreation::UnknownZone);
        };
        let grant = match decide(&tx, &zone, host, new.visibility)? {
            Ok(grant) => grant,
            Err(denial) => return Ok(SiteCreation::Refused(denial)),
        };
        let user_id = host.user_id();
        let instance = instance_names(&tx)?;
        let bases = site_bases(&tx)?;
        let former = former_hosts(&tx, new.app_host, ctx.now)?;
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
                if let Some(refusal) = obstacle(&tx, &zone, name, layers, user_id, ctx.now)? {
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
                    if obstacle(&tx, &zone, &name, layers, user_id, ctx.now)?.is_none() {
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
            let (own, _changed) = own_limits(&tx, user_id)?;
            let most = own.sites_in(&quotas(&tx)?);
            if names_of(&tx, user_id, Some((&base, name.as_str())), ctx.now)? >= most {
                return Ok(SiteCreation::TooManySites(most));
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
        let site = Site {
            id: tx.last_insert_rowid(),
            zone: zone.domain.to_string(),
            address: site_address(name.as_str(), &base),
            name: name.to_string(),
            chosen,
            owner_id: user_id,
            visibility: new.visibility,
            created_at: ctx.now,
            updated_at: ctx.now,
            first_published_at: None,
            name_held_until,
        };
        audit(
            &tx,
            ctx,
            Change::Created.as_str(),
            SITE_KIND,
            &site.id.to_string(),
        )?;
        finish(tx, ctx.dry_run)?;
        Ok(SiteCreation::Created { site, grant })
    }

    /// Changes who may see a site of `host`. To make it public, the caller must be allowed to have a
    /// public site there now; to make it internal, owning it is enough, also in a disabled zone. An
    /// anonymous site has no owner, so nobody changes it.
    ///
    /// # Errors
    ///
    /// As [`Database::may_host`]. Every refusal is an outcome.
    pub fn change_visibility(
        &self,
        zone: &Domain,
        name: &Subdomain,
        host: &SiteHost<'_>,
        visibility: Visibility,
        ctx: &WriteContext,
    ) -> Result<VisibilityChange, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let (Some(stored), Some(site)) =
            (read_zone(&tx, zone)?, read_site(&tx, zone, name.as_str())?)
        else {
            answers_for_routes(ctx);
            return Ok(VisibilityChange::NotFound);
        };
        if site.owner_id.is_none() || site.owner_id != host.user_id() {
            answers_for_routes(ctx);
            return Ok(VisibilityChange::NotFound);
        }
        if visibility == Visibility::Public
            && let Err(denial) = decide(&tx, &stored, host, visibility)?
        {
            return Ok(VisibilityChange::Refused(denial));
        }
        if site.visibility == visibility {
            answers_for_routes(ctx);
            return Ok(VisibilityChange::Done(Change::Unchanged, site));
        }
        let _rows = tx.execute(
            "UPDATE sites SET visibility = ?1, updated_at = ?2 WHERE id = ?3",
            params![visibility.as_str(), ctx.now, site.id],
        )?;
        let _rows = tx.execute(
            "INSERT INTO audit_log (at, actor, action, kind, key, before, after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                ctx.now,
                ctx.actor,
                Change::Updated.as_str(),
                SITE_KIND,
                site.id.to_string(),
                site.visibility.as_str(),
                visibility.as_str()
            ],
        )?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(VisibilityChange::Done(
            Change::Updated,
            Site {
                visibility,
                updated_at: ctx.now,
                ..site
            },
        ))
    }

    /// Notes that a site is published at `now`. Only the first time counts: a later one, with other content or
    /// after the site was offline, changes nothing. An unknown site is no error, it may just have been deleted.
    ///
    /// Whoever publishes a site calls this (#49), for a site of any visibility. Without it the name of the site
    /// is not held after its deletion.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn note_published(&self, zone: &Domain, name: &Subdomain, now: i64) -> Result<(), DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let _rows = tx.execute(
            "UPDATE sites SET first_published_at = ?3
             WHERE zone_id = (SELECT id FROM zones WHERE dns_name = ?1) AND name = ?2
               AND first_published_at IS NULL",
            params![zone.as_str(), name.as_str(), now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a site; `None` when there is none. Who may do that is up to the caller. The name stays with
    /// its owner until [`Site::name_hold`].
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn delete_site(
        &self,
        zone: &Domain,
        name: &Subdomain,
        ctx: &WriteContext,
    ) -> Result<Option<Site>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(site) = read_site(&tx, zone, name.as_str())? else {
            answers_for_routes(ctx);
            return Ok(None);
        };
        delete_in(&tx, &site, ctx)?;
        finish(tx, ctx.dry_run)?;
        answers_for_routes(ctx);
        Ok(Some(site))
    }

    /// One site.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn site(&self, zone: &Domain, name: &Subdomain) -> Result<Option<Site>, DbError> {
        read_site(&*self.lock()?, zone, name.as_str())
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

    /// What is wrong with the settings that decide about new sites, a sentence for each group that cannot be
    /// read. While there is one, no site is created until an admin replaces it, which works all the same.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn broken_site_settings(&self) -> Result<Vec<&'static str>, DbError> {
        let conn = self.lock()?;
        let groups = [
            instance_names(&conn).map(|_names| ()),
            quotas(&conn).map(|_quotas| ()),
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
    /// how many.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_ended_name_holds(&self, now: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let ended = tx.execute("DELETE FROM site_name_holds WHERE held_until <= ?1", [now])?;
        let former = tx.execute("DELETE FROM app_addresses WHERE held_until <= ?1", [now])?;
        tx.commit()?;
        Ok(ended.saturating_add(former))
    }
}

#[cfg(test)]
#[path = "sites_tests.rs"]
mod tests;
