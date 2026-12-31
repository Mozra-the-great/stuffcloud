//! What is stored about an account, table by table (A-11, ADR 0045), and reading it for its owner.
//!
//! [`TABLES`] names every column of the database and says what becomes of it: whether the export of an
//! account shows it, why not if it does not, and which rows belong to an account. It is the one
//! place a package that adds a table or a column extends:
//!
//! - A test compares it with the schema, so a new column does not get in without a decision.
//! - A table with a reference to an account has to say how its rows are found ([`StoredTable::rows`]),
//!   and a test looks for them after a deletion ([`crate::account_deletion`]).
//! - What is [`Column::Shown`] is read by [`Database::export_account`] into [`AccountData`], and a test of the
//!   app looks for the value of each such column in the document.
//!
//! The rows of the audit log are read apart from the rest, in pages ([`Database::account_audit_page`]): they are
//! the one part without a fixed bound.

use rusqlite::{Connection, OptionalExtension, params};
use stuffcloud_core::account_limits::AccountLimits;
use stuffcloud_core::session::{SignedInWith, latest_start};

use crate::account_limits::own_limits;
use crate::admin_accounts::read_details;
use crate::audit_log::{AUDIT_PAGE_SPAN, AuditPage, COLUMNS, entry};
use crate::auth::{USER_KIND, actor, audit, read_user};
use crate::sessions::way_from;
use crate::store::WriteContext;
use crate::{
    AccountDetails, ApiToken, Database, DbError, HeldName, Passkey, RecordedChange,
    SecondFactorStatus, Site, passkeys, second_factor, sign_in_changes, sites, tokens, zones,
};

/// Audit action of an export; the row's key is the internal id of the account.
pub const ACCOUNT_EXPORTED: &str = "user.exported";

/// What the export of an account does with a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The owner gets it.
    Shown,
    /// A password hash, a key, a code or the hash of a token: it proves who somebody is, so it leaves the
    /// database for nobody.
    Secret,
    /// A number or mark that only the app can use (an id, a counter, a state of work).
    Internal,
    /// Something about somebody else.
    Others,
    /// Not about an account at all.
    Instance,
}

/// A table of the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredTable {
    /// Its name.
    pub name: &'static str,
    /// Every column, in the order of the schema.
    pub columns: &'static [(&'static str, Column)],
    /// The condition that finds the rows of the account `?1`; they go with the account. `None`: the
    /// table has no rows of an account.
    pub rows: Option<&'static str>,
}

use Column::{Instance, Internal, Others, Secret, Shown};

/// Every table of the database, by name.
///
/// **For reviewers**: the tests compare this list with the schema, and they believe what it says. Two things get past
/// them, so look for them in every change:
///
/// - A new table without a foreign key to `users` that is marked [`Column::Instance`] as a whole, although it holds
///   something about a person.
/// - Something about a person in a column that is listed already: `resources.body`, a new `credentials.kind`, a new name
///   in `instance_state`. No schema changes, so no test fails.
pub const TABLES: &[StoredTable] = &[
    StoredTable {
        name: "account_limits",
        columns: &[
            ("user_id", Internal),
            ("sites", Shown),
            ("updated_at", Shown),
            ("storage_megabytes", Shown),
            ("site_megabytes", Shown),
            ("site_files", Shown),
            ("site_folders", Shown),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "api_tokens",
        columns: &[
            ("id", Internal),
            ("user_id", Internal),
            ("name", Shown),
            ("token_hash", Secret),
            ("prefix", Shown),
            ("scopes", Shown),
            ("expires_at", Shown),
            ("created_at", Shown),
            ("updated_at", Shown),
            ("last_used_at", Shown),
            ("issued_by_token_id", Internal),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "app_addresses",
        columns: &[
            ("host", Instance),
            ("held_until", Instance),
            ("last_used", Instance),
            ("last_seen", Instance),
        ],
        rows: None,
    },
    // The rows stay: they name an account by its number only, and the number leads to nobody once the
    // account is gone.
    StoredTable {
        name: "audit_log",
        columns: &[
            ("id", Internal),
            ("at", Shown),
            ("actor", Shown),
            ("action", Shown),
            ("kind", Shown),
            ("key", Others),
            ("category", Internal),
            ("before", Shown),
            ("after", Shown),
        ],
        rows: None,
    },
    StoredTable {
        name: "credentials",
        columns: &[
            ("id", Internal),
            ("user_id", Internal),
            ("kind", Internal),
            ("label", Internal),
            ("data", Secret),
            ("created_at", Shown),
            ("last_used_at", Shown),
            ("confirmed_at", Shown),
            ("last_step", Internal),
            ("failed_attempts", Shown),
            ("last_failed_at", Shown),
            ("enrolment_session_id", Internal),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "edge_file",
        columns: &[
            ("id", Instance),
            ("last", Instance),
            ("next", Instance),
            ("written", Instance),
            ("writing", Instance),
            ("deleted", Instance),
        ],
        rows: None,
    },
    // The copy says until when the account has time, or would have without its factor.
    StoredTable {
        name: "factor_times",
        columns: &[
            ("user_id", Internal),
            ("length_ms", Internal),
            ("used_ms", Internal),
            ("running_from", Internal),
            ("stopped_from", Internal),
            ("over_at", Internal),
            ("mail", Internal),
            ("mail_failures", Internal),
            ("mail_next_at", Internal),
        ],
        rows: Some("user_id = ?1"),
    },
    // The copy says it at each site.
    StoredTable {
        name: "hosting_periods",
        columns: &[
            ("site_id", Internal),
            ("cause", Shown),
            ("used_ms", Internal),
            ("lost_at", Shown),
            ("lost_from", Internal),
            ("ends_at", Shown),
            ("over_after", Internal),
            ("back_at", Internal),
            ("seen_ms", Internal),
            ("mail", Internal),
            ("mail_failures", Internal),
            ("mail_next_at", Internal),
        ],
        rows: Some("site_id IN (SELECT id FROM sites WHERE owner_id = ?1)"),
    },
    StoredTable {
        name: "instance_state",
        columns: &[("name", Instance), ("value", Instance)],
        rows: None,
    },
    StoredTable {
        name: "invitations",
        columns: &[
            ("id", Internal),
            ("token_hash", Secret),
            ("email", Others),
            ("created_by", Internal),
            ("created_at", Shown),
            ("expires_at", Shown),
        ],
        rows: Some("created_by = ?1 OR email = (SELECT email FROM users WHERE id = ?1)"),
    },
    // Work for the blocklist, normally for seconds: a site that a moderator blocked, or one that was deleted while reports waited.
    StoredTable {
        name: "judged_sites",
        columns: &[
            ("site_id", Internal),
            ("case_id", Internal),
            ("site_base", Internal),
            ("name", Internal),
            ("is_text", Internal),
            ("reason", Others),
            ("digests", Others),
        ],
        rows: Some(
            "case_id IN (SELECT id FROM report_cases WHERE owner_id = ?1)
                    OR site_id IN (SELECT id FROM sites WHERE owner_id = ?1)",
        ),
    },
    StoredTable {
        name: "oidc_identities",
        columns: &[
            ("id", Internal),
            ("user_id", Internal),
            ("issuer", Shown),
            ("subject", Shown),
            ("created_at", Shown),
            ("last_login_at", Shown),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "passkeys",
        columns: &[
            ("id", Internal),
            ("user_id", Internal),
            ("public_id", Shown),
            ("credential_id", Internal),
            ("public_key", Internal),
            ("user_handle", Internal),
            ("rp_id", Shown),
            ("name", Shown),
            ("sign_count", Internal),
            ("backup_eligible", Internal),
            ("backed_up", Shown),
            ("transports", Internal),
            ("created_at", Shown),
            ("updated_at", Shown),
            ("last_used_at", Shown),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "password_resets",
        columns: &[
            ("id", Internal),
            ("token_hash", Secret),
            ("user_id", Internal),
            ("created_by", Others),
            ("created_at", Shown),
            ("expires_at", Shown),
            ("origin", Internal),
        ],
        rows: Some("user_id = ?1 OR created_by = ?1"),
    },
    StoredTable {
        name: "plain_text_traces",
        columns: &[
            ("id", Instance),
            ("written", Instance),
            ("removed", Instance),
        ],
        rows: None,
    },
    StoredTable {
        name: "recovery_codes",
        columns: &[
            ("id", Internal),
            ("user_id", Internal),
            ("code_hash", Secret),
            ("created_at", Shown),
            ("used_at", Internal),
            ("salt", Secret),
        ],
        rows: Some("user_id = ?1"),
    },
    // What strangers said about a site, and what a moderator thinks of it. The owner is told that a site is blocked, and not that somebody
    // reported it: the note could say who it was.
    StoredTable {
        name: "report_cases",
        columns: &[
            ("id", Internal),
            ("site_id", Internal),
            ("owner_id", Internal),
            ("address", Internal),
            ("opened_at", Others),
            ("last_at", Others),
            ("handled_at", Others),
            ("taken_down", Others),
            ("note", Others),
            ("banned_at", Others),
            ("ban_reason", Others),
        ],
        rows: Some("owner_id = ?1"),
    },
    StoredTable {
        name: "resources",
        columns: &[
            ("id", Instance),
            ("kind", Instance),
            ("key", Instance),
            ("body", Instance),
            ("etag", Instance),
            ("created_at", Instance),
            ("updated_at", Instance),
            ("managed", Instance),
        ],
        rows: None,
    },
    StoredTable {
        name: "schema_migrations",
        columns: &[
            ("version", Instance),
            ("name", Instance),
            ("checksum", Instance),
            ("applied_at", Instance),
        ],
        rows: None,
    },
    StoredTable {
        name: "second_factor_challenges",
        columns: &[
            ("id", Internal),
            ("token_hash", Secret),
            ("user_id", Internal),
            ("created_at", Internal),
            ("expires_at", Internal),
            ("failures", Internal),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "second_factor_failures",
        columns: &[
            ("id", Internal),
            ("credential_id", Internal),
            ("at", Internal),
        ],
        rows: Some("credential_id IN (SELECT id FROM credentials WHERE user_id = ?1)"),
    },
    StoredTable {
        name: "secrets",
        columns: &[
            ("version", Instance),
            ("kind", Instance),
            ("key", Instance),
            ("field", Instance),
            ("key_id", Instance),
            ("nonce", Instance),
            ("ciphertext", Instance),
            ("set_at", Instance),
        ],
        rows: None,
    },
    StoredTable {
        name: "sessions",
        columns: &[
            ("id", Internal),
            ("token_hash", Secret),
            ("csrf_hash", Secret),
            ("user_id", Internal),
            ("created_at", Shown),
            ("last_seen_at", Shown),
            ("stepped_up_at", Shown),
            ("public_id", Internal),
            ("signed_in_with", Shown),
        ],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "sign_in_changes",
        columns: &[
            ("id", Internal),
            ("user_id", Internal),
            ("kind", Shown),
            ("at", Shown),
            ("mail", Internal),
            ("failures", Internal),
            ("next_at", Internal),
        ],
        rows: Some("user_id = ?1"),
    },
    // The copy says it at the site.
    StoredTable {
        name: "site_blocks",
        columns: &[
            ("site_id", Internal),
            ("blocked_at", Shown),
            // What moderators say to each other.
            ("note", Others),
            ("message", Shown),
            ("appeal_note", Others),
            ("block_content", Internal),
            // What the owner says.
            ("appealed_at", Shown),
            ("appeal", Shown),
        ],
        rows: Some("site_id IN (SELECT id FROM sites WHERE owner_id = ?1)"),
    },
    StoredTable {
        name: "site_drafts",
        columns: &[
            ("site_id", Internal),
            ("draft", Internal),
            ("state", Internal),
            ("goes_online", Internal),
            // The end that the site gets in a moment, when this version is in its place.
            ("sets_end", Internal),
            ("ends_at", Internal),
            ("bytes", Shown),
            ("files", Shown),
            ("folders", Shown),
            ("created_at", Shown),
            ("updated_at", Shown),
            // The number of the account itself, for the audit row that follows in a moment.
            ("publish_actor", Internal),
            // What `site_texts` has in a moment, when this version is in its place.
            ("text", Internal),
        ],
        rows: Some("site_id IN (SELECT id FROM sites WHERE owner_id = ?1)"),
    },
    // The copy says that a text has one, and since when.
    StoredTable {
        name: "site_edit_links",
        columns: &[
            ("site_id", Internal),
            ("token_hash", Secret),
            ("created_at", Shown),
        ],
        rows: Some("site_id IN (SELECT id FROM sites WHERE owner_id = ?1)"),
    },
    // Only sites without an account have one, so no account has a row here (ADR 0083). It is looked for all the same.
    StoredTable {
        name: "site_keys",
        columns: &[
            ("site_id", Internal),
            ("token_hash", Secret),
            ("created_at", Internal),
        ],
        rows: Some("site_id IN (SELECT id FROM sites WHERE owner_id = ?1)"),
    },
    // The rows of an account go; the name stays held for a while, for nobody (ADR 0047).
    StoredTable {
        name: "site_name_holds",
        columns: &[
            ("site_base", Shown),
            ("name", Shown),
            ("owner_id", Internal),
            ("held_until", Shown),
            ("anonymous", Internal),
            // Only in a row that is held for nobody.
            ("case_id", Internal),
            ("else_until", Internal),
        ],
        rows: Some("owner_id = ?1"),
    },
    // Work for the clean-up of the files, normally for seconds. A row stays without the account until its files are gone.
    StoredTable {
        name: "site_removals",
        columns: &[
            ("id", Internal),
            ("site_base", Internal),
            ("name", Internal),
            ("draft", Internal),
            ("owner_id", Internal),
            ("requested_at", Internal),
        ],
        rows: Some("owner_id = ?1"),
    },
    // As above.
    StoredTable {
        name: "site_reports",
        columns: &[
            ("id", Internal),
            ("case_id", Internal),
            ("file_id", Internal),
            ("reason", Others),
            ("note", Others),
            ("reported_at", Others),
            ("not_kept", Others),
        ],
        rows: Some("case_id IN (SELECT id FROM report_cases WHERE owner_id = ?1)"),
    },
    // The content of a text is in its raw files, which the copy has with the files of the site.
    StoredTable {
        name: "site_texts",
        columns: &[
            ("site_id", Internal),
            ("record", Shown),
            // How the app wrote the page, and when it failed to write it again. Whether its owner wants pictures is in the record.
            ("renderer", Internal),
            ("rewrite_failed_at", Internal),
            ("pictures", Internal),
            // Which version of a text it is that can be read once. That it can be is in the record.
            ("read_id", Internal),
            ("read_at", Shown),
            ("read_presumed", Shown),
            ("read_unknown", Shown),
            ("wipe_at", Internal),
        ],
        rows: Some("site_id IN (SELECT id FROM sites WHERE owner_id = ?1)"),
    },
    // The zone is shown as its domain.
    StoredTable {
        name: "sites",
        columns: &[
            ("id", Internal),
            ("zone_id", Shown),
            ("name", Shown),
            ("chosen", Shown),
            ("owner_id", Internal),
            ("visibility", Shown),
            ("created_at", Shown),
            ("updated_at", Shown),
            ("first_published_at", Shown),
            ("name_held_until", Shown),
            ("state", Shown),
            ("expires_at", Shown),
            ("grace_from", Internal),
            ("bytes", Shown),
            ("files", Shown),
            ("folders", Shown),
            // The export says whether there is one.
            ("password_hash", Secret),
            ("password_version", Internal),
        ],
        rows: Some("owner_id = ?1"),
    },
    StoredTable {
        name: "users",
        columns: &[
            ("id", Internal),
            ("login", Shown),
            ("kind", Shown),
            ("role", Shown),
            ("email", Shown),
            ("created_at", Shown),
            ("updated_at", Shown),
            ("disabled_at", Shown),
            ("admin_until", Shown),
            ("provider_only_since", Shown),
            ("provider_seen_at", Shown),
        ],
        rows: Some("id = ?1"),
    },
    // The zone is shown as its domain.
    StoredTable {
        name: "zone_hosters",
        columns: &[("zone_id", Shown), ("user_id", Internal)],
        rows: Some("user_id = ?1"),
    },
    StoredTable {
        name: "zone_reserved_names",
        columns: &[("zone_id", Instance), ("name", Instance)],
        rows: None,
    },
    StoredTable {
        name: "zones",
        columns: &[
            ("id", Instance),
            ("dns_name", Instance),
            ("sub_level", Instance),
            ("site_base", Instance),
            ("enabled", Instance),
            ("hosting_roles", Instance),
            ("accounts_only", Instance),
            ("anonymous_hosting", Instance),
            ("public_sites", Instance),
            ("interstitial", Instance),
            ("dns_provider", Instance),
            ("managed", Instance),
            ("created_at", Instance),
            ("updated_at", Instance),
        ],
        rows: None,
    },
];

/// A browser session, without its tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionTimes {
    /// When it began (Unix milliseconds).
    pub created_at: i64,
    /// Its last recorded use.
    pub last_seen_at: i64,
    /// When its owner last confirmed it.
    pub stepped_up_at: Option<i64>,
    /// How its owner logged in; `None` when that was not stored yet.
    pub signed_in_with: Option<SignedInWith>,
}

/// An account at an identity provider that logs in to this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedIdentity {
    /// The provider.
    pub issuer: String,
    /// What the provider calls the person.
    pub subject: String,
    /// Unix milliseconds.
    pub created_at: i64,
    /// The last login with it.
    pub last_login_at: Option<i64>,
}

/// From when to when something works (Unix milliseconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Validity {
    /// When it was made.
    pub created_at: i64,
    /// When it ends.
    pub expires_at: i64,
}

/// All that is stored about an account, without the rows of the audit log. No secret and no hash of one is
/// meant to leave the app: the documents are built from the parts field by field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountData {
    /// The account.
    pub account: AccountDetails,
    /// When its password was set.
    pub password_set_at: Option<i64>,
    /// The last login with the password.
    pub password_last_used_at: Option<i64>,
    /// The authenticator app and the recovery codes.
    pub second_factor: SecondFactorStatus,
    /// The last use of the authenticator app.
    pub totp_last_used_at: Option<i64>,
    /// When the provider last said who the person is.
    pub provider_seen_at: Option<i64>,
    /// The passkeys.
    pub passkeys: Vec<Passkey>,
    /// The accounts at identity providers.
    pub identities: Vec<LinkedIdentity>,
    /// The sessions.
    pub sessions: Vec<SessionTimes>,
    /// The live API tokens.
    pub tokens: Vec<ApiToken>,
    /// The last changes to the ways to log in.
    pub sign_in_changes: Vec<RecordedChange>,
    /// The pending invitations it made.
    pub invitations: Vec<Validity>,
    /// The reset link that waits for it.
    pub reset_link: Option<Validity>,
    /// Its sites.
    pub sites: Vec<Site>,
    /// The ids of the sites that cannot be read, so they are not among them.
    pub unreadable_sites: Vec<i64>,
    /// The names of deleted sites that only this account can take.
    pub held_names: Vec<HeldName>,
    /// The limits an admin set for this account.
    pub limits: AccountLimits,
    /// When they were set last; `None` without any.
    pub limits_changed_at: Option<i64>,
    /// The domains of the zones that name this account among those who may host.
    pub hosting_zones: Vec<String>,
    /// The id the audit rows of this export lie before: where [`Database::account_audit_page`] starts.
    pub audit_before: i64,
}

/// The creation and last use of a credential.
fn credential_times(
    conn: &Connection,
    user_id: i64,
    kind: &str,
) -> Result<Option<(i64, Option<i64>)>, DbError> {
    Ok(conn
        .query_row(
            "SELECT created_at, last_used_at FROM credentials WHERE user_id = ?1 AND kind = ?2",
            params![user_id, kind],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn sessions(conn: &Connection, user_id: i64) -> Result<Vec<SessionTimes>, DbError> {
    let mut statement = conn.prepare(
        "SELECT created_at, last_seen_at, stepped_up_at, signed_in_with FROM sessions
         WHERE user_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([user_id], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    rows.map(|row| {
        let (created_at, last_seen_at, stepped_up_at, way) = row?;
        Ok(SessionTimes {
            created_at,
            last_seen_at,
            stepped_up_at,
            signed_in_with: way_from(way)?,
        })
    })
    .collect()
}

pub(crate) fn identities(conn: &Connection, user_id: i64) -> Result<Vec<LinkedIdentity>, DbError> {
    let mut statement = conn.prepare(
        "SELECT issuer, subject, created_at, last_login_at FROM oidc_identities
         WHERE user_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([user_id], |row| {
        Ok(LinkedIdentity {
            issuer: row.get(0)?,
            subject: row.get(1)?,
            created_at: row.get(2)?,
            last_login_at: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The rows of `sql` for the account that still work at `now`.
fn valid(conn: &Connection, sql: &str, user_id: i64, now: i64) -> Result<Vec<Validity>, DbError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params![user_id, now, latest_start(now)], |row| {
        Ok(Validity {
            created_at: row.get(0)?,
            expires_at: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn read(conn: &Connection, user_id: i64, now: i64) -> Result<AccountData, DbError> {
    let password = credential_times(conn, user_id, "password")?;
    let (limits, limits_changed_at) = own_limits(conn, user_id)?;
    let (sites, unreadable_sites) = sites::sites_of(conn, user_id)?;
    Ok(AccountData {
        account: read_details(conn, user_id)?,
        password_set_at: password.map(|(set_at, _used)| set_at),
        password_last_used_at: password.and_then(|(_set_at, used)| used),
        second_factor: second_factor::status(conn, user_id, now)?,
        totp_last_used_at: credential_times(conn, user_id, "totp")?.and_then(|(_made, used)| used),
        provider_seen_at: conn.query_row(
            "SELECT provider_seen_at FROM users WHERE id = ?1",
            [user_id],
            |row| row.get(0),
        )?,
        passkeys: passkeys::select(conn, "user_id = ?1", [user_id])?,
        identities: identities(conn, user_id)?,
        sessions: sessions(conn, user_id)?,
        tokens: tokens::live_tokens_of(conn, user_id, now)?,
        sign_in_changes: sign_in_changes::read(conn, user_id)?,
        invitations: valid(
            conn,
            "SELECT created_at, expires_at FROM invitations
             WHERE created_by = ?1 AND expires_at > ?2 AND created_at <= ?3 ORDER BY id",
            user_id,
            now,
        )?,
        reset_link: valid(
            conn,
            "SELECT created_at, expires_at FROM password_resets
             WHERE user_id = ?1 AND expires_at > ?2 AND created_at <= ?3",
            user_id,
            now,
        )?
        .pop(),
        sites,
        unreadable_sites,
        held_names: sites::names_held_for(conn, user_id, now)?,
        limits,
        limits_changed_at,
        hosting_zones: zones::zones_naming(conn, user_id)?,
        audit_before: conn.query_row(
            "SELECT COALESCE(MAX(id), 0) + 1 FROM audit_log",
            [],
            |row| row.get(0),
        )?,
    })
}

impl Database {
    /// Reads all that is stored about an account, for its owner, and writes down that this was asked
    /// ([`ACCOUNT_EXPORTED`]). `None`: there is no such account.
    ///
    /// The audit row is written whatever `ctx.dry_run` says: the data is handed out either way.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`], [`DbError::Poisoned`], and what [`crate::caller`] refuses.
    pub fn export_account(
        &self,
        user_id: i64,
        ctx: &WriteContext,
    ) -> Result<Option<AccountData>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if read_user(&tx, user_id)?.is_none() {
            return Ok(None);
        }
        audit(
            &tx,
            ctx.now,
            ctx.actor.as_deref(),
            ACCOUNT_EXPORTED,
            USER_KIND,
            &user_id.to_string(),
        )?;
        let data = read(&tx, user_id, ctx.now)?;
        tx.commit()?;
        Ok(Some(data))
    }

    /// The audit rows of an account among the next [`AUDIT_PAGE_SPAN`] ids before `before`, newest first: what it
    /// did, with a session or a token, and what was done to the account itself.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn account_audit_page(&self, user_id: i64, before: i64) -> Result<AuditPage, DbError> {
        self.account_audit_within(user_id, before, AUDIT_PAGE_SPAN)
    }

    /// [`Self::account_audit_page`] with the most ids to look at.
    fn account_audit_within(
        &self,
        user_id: i64,
        before: i64,
        span: i64,
    ) -> Result<AuditPage, DbError> {
        let conn = self.lock()?;
        let oldest: i64 =
            conn.query_row("SELECT COALESCE(MIN(id), 0) FROM audit_log", [], |row| {
                row.get(0)
            })?;
        let floor = before.saturating_sub(span);
        let name = actor(user_id);
        // `NOT INDEXED` and the range of names as in `audit_log::statement`.
        let entries = conn
            .prepare(&format!(
                "SELECT {COLUMNS} FROM audit_log NOT INDEXED
                 WHERE id >= ?1 AND id < ?2
                   AND (actor = ?3 OR (actor > ?4 AND actor < ?5) OR (kind = ?6 AND key = ?7))
                 ORDER BY id DESC"
            ))?
            .query_map(
                params![
                    floor,
                    before,
                    name,
                    format!("{name}/"),
                    format!("{name}0"),
                    USER_KIND,
                    user_id.to_string(),
                ],
                entry,
            )?
            .collect::<Result<_, _>>()?;
        Ok(AuditPage {
            entries,
            next: (floor > oldest).then_some(floor),
        })
    }
}

#[cfg(test)]
#[path = "account_data_tests.rs"]
pub(crate) mod tests;
