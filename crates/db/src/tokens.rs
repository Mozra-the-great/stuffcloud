//! API tokens and service accounts (A-08, ADR 0023, SPEC 10.4): the storage side.
//!
//! - A token is a row of `api_tokens`, keyed by its owner and its name. The database holds the
//!   SHA-256 of the secret's 32 random bytes ([`crate::token_hash`]) and the secret's visible
//!   prefix, never the secret: a copy of the database does not contain a usable token.
//! - Writes follow the resource conventions (ADR 0010): [`Database::put_token`] creates or
//!   changes a token's scopes and expiry idempotently, with `If-Match` / `If-None-Match`
//!   ([`Preconditions`]) and dry runs; its entity tag is derived from owner, name, scopes and
//!   expiry ([`ApiToken::etag`]), never from the secret. A new secret only comes with a create
//!   or a rotation ([`Database::rotate_token`]); revoking ([`Database::revoke_token`]) deletes the
//!   row. Every lookup reads the database ([`Database::find_token`]), so a revoked or expired
//!   token is refused at its next request; nothing is cached.
//! - An expired token counts as gone everywhere: reads skip it, a `PUT` of its name creates a
//!   new token (with a new secret: an expired secret never comes back to life), a rotation or
//!   revocation finds nothing and changes nothing (#357), and the periodic purge deletes it, a batch
//!   at a time ([`Database::purge_expired_api_tokens`]).
//! - An account never has more than [`MAX_TOKENS_PER_ACCOUNT`] rows, expired ones included (#337):
//!   every create first deletes the account's expired tokens and then counts what is left. So an
//!   expired token takes no place (#306), and nobody fills the table with tokens that live for a
//!   second. The one exception are expired tokens that the sending token descends from: they
//!   would take the sender with them, so they stay until the purge and take a place.
//! - `last_used_at` is written at most every [`crate::TOUCH_INTERVAL_MS`] per token, so a busy client
//!   does not turn every request into a write, and an unknown or expired token never writes.
//!   That write is best effort: when it fails (a full disk, a lock of another process) the token
//!   is still accepted, and the caller is told ([`Database::find_token`], #306). It never waits for
//!   another process's lock, because everybody else would wait with it (#337).
//! - A stored scope that this build does not know (a newer release wrote it before a rollback)
//!   grants nothing and fails nothing: the token stays in every list and can be revoked
//!   ([`ApiToken::unknown_scopes`], #306). Every write of the token drops it, so it does not come
//!   back with the next upgrade on a token whose owner was never shown it.
//! - Service accounts are accounts of kind `service` ([`Database::put_service_account`]): no
//!   password, no session, tokens only. They are a resource keyed by login name whose writable
//!   shape is the role.
//! - A token made by another token records it (`issued_by`, ADR 0023 addendum, #299): revoking
//!   the parent, rotating it, or narrowing it so that a child no longer lies within it
//!   ([`stuffcloud_core::api_token::within_issuer`]) revokes the children and, through them,
//!   every descendant, in the same transaction, one audit row each. Revoking every token of an
//!   account ([`Database::revoke_all_tokens`]) takes their descendants with them, and so do
//!   deleting a service account, redeeming a password reset and ending every session with
//!   the tokens ([`Database::sign_out_everywhere`]).
//! - A token that sends a write ([`ActingToken`], #317) changes or rotates only itself and the
//!   tokens it made, directly or through others, so nothing it can reach escapes the cascade.
//!   The write selects it by its id and the hash of the secret the request authenticated with,
//!   inside the write's transaction: a token revoked, rotated or expired while its request ran
//!   does nothing, and one narrowed meanwhile grants nothing beyond what it holds now.
//! - What a token may do is its scopes within its owner's role as stored now (#320): the row of
//!   the token that sends a write is read with its owner's role in the same query, so a role
//!   lowered while the request ran grants nothing beyond the new role. Lowering an account's
//!   role ([`Database::put_service_account`], [`Database::set_role`]) narrows every token of it
//!   at once: what its tokens made beyond what they may do now is revoked, with everything that
//!   made, also for other accounts.
//! - A token that is revoked or rotated takes the invitations it created and nobody redeemed
//!   with it (#320): the creator is the actor of the invitation's `invitation.created` audit
//!   row, written in the same transaction and kept longer than any invitation lives (ADR 0035).
//! - A token that a session or the operator makes, rotates or widens is told to the person
//!   (ADR 0042), in the same transaction ([`crate::sign_in_changes`]). So are the sleeping tokens of a
//!   service account that a higher role wakes, whosever session or token gave the role (ADR 0046).
//! - Every change is a security event in the audit log with internal ids only (`user:<id>`,
//!   followed by `/session` or `/token:<id>` when the credential is known, or `bootstrap` as the
//!   actor, the token's or account's id as the key): no name, no prefix, no secret, no hash.

use std::collections::{BTreeSet, HashSet};

use rusqlite::{Connection, OptionalExtension, Params, Row, Transaction, params};
use stuffcloud_core::account::{Identifier, Login};
use stuffcloud_core::api_token::within_issuer;
use stuffcloud_core::etag::EntityTag;
use stuffcloud_core::policy::{Account, Subject, effective};
use stuffcloud_core::scope::Scopes;
use stuffcloud_core::session::{Role, UserKind, latest_start};
use stuffcloud_core::sign_in_change::SignInChange;

use crate::accounts::{INVITATION_KIND, read_record};
use crate::admin_accounts::{is_disabled, revoke_own_invitations};
use crate::auth::{
    USER_KIND, User, audit, audit_role, read_user, token_actor, touch_due, user_from,
};
use crate::hosting_periods::{HostingMoves, follow_role};
use crate::provider_only::{FORGET_FUTURE_LOGIN, access_of};
use crate::required_factors::{lacks_factor, lacks_factor_column};
use crate::routes::{answers_for_routes, owns_sites, served_sites};
use crate::sessions::sign_out_in;
use crate::sign_in_changes::record as record_change;
use crate::site_life::restart_grace_of_account;
use crate::sites::{StrandedSites, files_wait_of, stranded_by_account};
use crate::store::{Change, Preconditions, WriteContext, etag_for, finish};
use crate::{Database, DbError, SiteFiles, TokenHash, without_waiting};

/// Audit kind of token rows (and the kind of their entity tags).
pub const TOKEN_KIND: &str = "token";

/// The kind of the entity tag of a service account.
pub const SERVICE_ACCOUNT_KIND: &str = "service-account";

/// Most tokens one account may hold; creating more is refused, so a stolen token or session
/// cannot fill the database.
pub const MAX_TOKENS_PER_ACCOUNT: usize = 100;

/// How many expired tokens one call of [`Database::purge_expired_api_tokens`] looks at.
pub const PURGE_BATCH: usize = 100;

/// A stored token (never its secret or its hash).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiToken {
    /// Internal id (in audit rows).
    pub id: i64,
    /// The account the token belongs to, as stored now.
    pub owner: User,
    /// The name, unique per owner.
    pub name: String,
    /// The first twelve characters of the secret (`sct_` and eight hex digits).
    pub prefix: String,
    /// What the token may do (within its owner's role).
    pub scopes: Scopes,
    /// Whether the row also names something this build does not know as a scope. It grants
    /// nothing; a change or a rotation of the token deletes it from the row, and a narrowed
    /// issuer revokes the token, because nobody can say whether it still lies within it.
    pub unknown_scopes: bool,
    /// When it stops working (Unix milliseconds); `None`: never.
    pub expires_at: Option<i64>,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Unix milliseconds of the last change of its scopes, expiry or secret.
    pub updated_at: i64,
    /// Unix milliseconds of the last recorded use (at most one write a minute); `None`: never
    /// used.
    pub last_used_at: Option<i64>,
    /// The id of the token that made this one (`None`: a browser session, the command line or
    /// the bootstrap made it, or it was made before the provenance was recorded). Its
    /// revocation, rotation or narrowing revokes this token.
    pub issued_by: Option<i64>,
    /// Whether its owner lacks the second factor it needs, as stored now ([`crate::required_factors`]):
    /// the token does nothing until there is one, and is not revoked.
    pub owner_lacks_factor: bool,
}

impl ApiToken {
    /// The opaque value of the token's strong entity tag: derived from owner, name, scopes and
    /// expiry, so a rotation (a new secret) keeps it and a change of what the token may do
    /// changes it.
    #[must_use]
    pub fn etag(&self) -> String {
        token_etag(self.owner.id, &self.name, &self.scopes, self.expires_at)
    }

    /// The entity tag as a value that preconditions can be compared with.
    #[must_use]
    pub fn entity_tag(&self) -> Option<EntityTag> {
        EntityTag::strong(&self.etag()).ok()
    }

    /// Whether the token has expired at `now` (from the exact millisecond of its expiry).
    #[must_use]
    pub fn is_expired(&self, now: i64) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }
}

/// The API token that sends a write of a token (#317): its id and the hash of the secret the
/// request authenticated with. The write selects the token by both inside its transaction, so a
/// token that was revoked, rotated or has expired since the request was authenticated does
/// nothing ([`TokenWrite::IssuerGone`], [`TokenRotate::IssuerGone`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActingToken {
    /// Internal id of the token.
    pub id: i64,
    /// SHA-256 of the secret the request authenticated with ([`crate::token_hash`]).
    pub hash: TokenHash,
}

/// What a token may do: what [`Database::put_token`] writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenFields {
    /// The scopes.
    pub scopes: Scopes,
    /// The expiry (Unix milliseconds); `None`: never.
    pub expires_at: Option<i64>,
    /// The API token that sends the write, when one does (`None`: a browser session, the
    /// command line or the bootstrap). A create records it as the new token's issuer (the
    /// provenance of an existing token never changes, and it is not part of its entity tag);
    /// a change is allowed only for the token itself and the tokens it made, and every write
    /// must lie within it as it is now (#317).
    pub issued_by: Option<ActingToken>,
}

/// The stored form of a new secret: its hash and its visible prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedSecret {
    /// SHA-256 of the secret's 32 bytes ([`crate::token_hash`]).
    pub hash: TokenHash,
    /// The visible prefix (`sct_` and eight hex digits).
    pub prefix: String,
}

/// Result of [`Database::find_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenLookup {
    /// The token is valid (its use was recorded when due).
    Active(ApiToken),
    /// The token is live, but its owner logs in through the provider only and has to do so again before it works
    /// ([`crate::provider_only`], ADR 0081). Its use is not recorded.
    Waiting(ApiToken),
    /// The token exists but has expired; it is refused (and purged later).
    Expired,
    /// No token has this hash (never issued, revoked, or rotated away).
    Unknown,
}

/// What [`Database::put_token`] did (or would do, in a dry run).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenToken {
    /// `Created` (the secret given was stored), `Updated` or `Unchanged`.
    pub change: Change,
    /// The token before the write (`None`: there was none, or it had expired).
    pub previous: Option<ApiToken>,
    /// The token after the write.
    pub current: ApiToken,
    /// The live tokens that the write ended. After a change that narrowed the token (fewer
    /// scopes or an earlier expiry): its children that exceed it and everything those made.
    /// After a create: those that went with the account's expired tokens, because one of these had
    /// made them (#348).
    pub revoked: Vec<ApiToken>,
}

/// Result of [`Database::put_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenWrite {
    /// The write went ahead (or would have, in a dry run).
    Written(Box<WrittenToken>),
    /// A precondition failed; nothing was written.
    PreconditionFailed,
    /// The owner holds [`MAX_TOKENS_PER_ACCOUNT`] tokens already; nothing was written.
    LimitReached,
    /// The owner does not exist (any more).
    UnknownOwner,
    /// An admin disabled the owner; a disabled account holds no token. Nothing was written.
    OwnerDisabled,
    /// The token that sends the write no longer has the secret the request authenticated with
    /// (it was revoked, rotated or has expired while the request ran); nothing was written.
    IssuerGone,
    /// The token written exists and is neither the token that sends the write nor one it made,
    /// directly or through others: a token changes only itself and its descendants (#317);
    /// nothing was written.
    ForeignToken,
    /// The fields do not lie within the token that sends the write as it is now (it was
    /// narrowed while the request ran); nothing was written.
    BeyondIssuer,
}

/// Result of [`Database::rotate_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenRotate {
    /// The token has the new secret now (or would, in a dry run); the old one is dead.
    Rotated {
        /// The token with its new prefix.
        token: Box<ApiToken>,
        /// The live tokens made by it, directly or through others: they are revoked with the
        /// rotation, because a rotation is what a leaked secret is answered with.
        revoked: Vec<ApiToken>,
    },
    /// There is no such token (or it has expired).
    NotFound,
    /// A precondition failed; nothing changed.
    PreconditionFailed,
    /// The token that sends the rotation no longer has the secret the request authenticated
    /// with (it was revoked, rotated or has expired while the request ran); nothing changed.
    IssuerGone,
    /// The token is neither the one that sends the rotation nor one it made, directly or
    /// through others: a token rotates only itself and its descendants (#317); nothing changed.
    ForeignToken,
    /// The token does not lie within the one that sends the rotation as it is now; nothing
    /// changed.
    BeyondIssuer,
}

/// Result of [`Database::revoke_token`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenRevoke {
    /// The token is deleted (or would be, in a dry run), and the live tokens made by it with it.
    Revoked {
        /// The token.
        token: Box<ApiToken>,
        /// The live tokens made by it, directly or through others.
        descendants: Vec<ApiToken>,
    },
    /// There is no such token (or it has expired).
    NotFound,
    /// A precondition failed; nothing changed.
    PreconditionFailed,
}

/// Result of [`Database::revoke_all_tokens`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenRevokeAll {
    /// Every token of the account is deleted (or would be, in a dry run), and everything they
    /// made, also for other accounts: the live ones, by owner and name.
    Revoked(Vec<ApiToken>),
    /// The account does not exist (any more).
    UnknownOwner,
}

/// What else ends when a person signs out everywhere, when they ask for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Along {
    /// Every API token of the account, and what they made.
    pub tokens: bool,
    /// Every edit link of the texts of the account.
    pub edit_links: bool,
}

/// What ended with [`Database::sign_out_everywhere`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedOut {
    /// How many sessions.
    pub sessions: usize,
    /// The live tokens that were revoked.
    pub tokens: Vec<ApiToken>,
    /// How many edit links.
    pub edit_links: usize,
}

/// Result of [`Database::put_service_account`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceWrite {
    /// The write went ahead (or would have, in a dry run).
    Written {
        /// `Created`, `Updated` (the role changed) or `Unchanged`.
        change: Change,
        /// The account before the write.
        previous: Option<User>,
        /// The account after the write.
        current: User,
        /// The live tokens that a lower role revoked: made by a token of the account beyond
        /// what that token may do now, and everything they made (#320).
        revoked: Vec<ApiToken>,
        /// The live tokens of the account that may do more with the new role than before: the role held
        /// back some of their scopes.
        woken: Vec<ApiToken>,
        /// Its published sites that it may not host any more, or may host again, because of the new role.
        hosting: Box<HostingMoves>,
    },
    /// A precondition failed; nothing was written.
    PreconditionFailed,
    /// A person has this login name: a service account cannot take it, and a person never
    /// becomes one.
    PersonExists,
}

/// Result of [`Database::delete_service_account`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceDelete {
    /// The account and its tokens are deleted (or would be, in a dry run).
    Deleted(User),
    /// The account still has sites; nothing changed.
    Stranded(StrandedSites),
    /// Files of its deleted sites wait, and nobody would delete them ([`SiteFiles::Stay`]); nothing changed.
    FilesRemain,
    /// No service account has this login name.
    NotFound,
    /// A precondition failed; nothing changed.
    PreconditionFailed,
}

/// The service account and its token that the bootstrap creates (SPEC 10.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootstrapToken<'a> {
    /// Login name of the service account (role `admin`).
    pub login: &'a Login,
    /// Name of the token.
    pub name: &'a str,
    /// What the token may do.
    pub fields: &'a TokenFields,
    /// The operator's secret, as hash and prefix.
    pub secret: &'a IssuedSecret,
}

/// The stored text of a set of scopes: space-separated, in their fixed order.
#[must_use]
pub fn scope_text(scopes: &Scopes) -> String {
    scopes
        .iter()
        .map(|scope| scope.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The opaque value of a token's strong entity tag (see [`ApiToken::etag`]).
#[must_use]
pub fn token_etag(owner_id: i64, name: &str, scopes: &Scopes, expires_at: Option<i64>) -> String {
    let expiry = expires_at.map_or_else(String::new, |at| at.to_string());
    etag_for(
        TOKEN_KIND,
        &format!("{owner_id}/{name}"),
        &format!("{}\n{expiry}", scope_text(scopes)),
    )
}

/// The opaque value of a service account's strong entity tag: its number, login name and role. The number
/// is never given again, so a tag does not fit a later account with the same name.
#[must_use]
pub fn service_account_etag(account: &User) -> String {
    etag_for(
        SERVICE_ACCOUNT_KIND,
        &format!("{}/{}", account.id, account.login),
        account.role.as_str(),
    )
}

/// The columns every token read selects, and the join with the owner.
const SELECT_TOKEN: &str = concat!(
    "SELECT t.id, t.name, t.prefix, t.scopes, t.expires_at, t.created_at,
            t.updated_at, t.last_used_at, u.id, u.login, u.kind, u.role, u.created_at,
            t.issued_by_token_id, ",
    lacks_factor_column!(),
    " FROM api_tokens t JOIN users u ON u.id = t.user_id"
);

/// The condition for the tokens made by the token `?1`, directly or through others (not `?1`
/// itself). `UNION` makes the walk stop even where a damaged file had a loop.
const DESCENDANTS: &str = "t.id IN (WITH RECURSIVE tree(id) AS (
         SELECT id FROM api_tokens WHERE issued_by_token_id = ?1
         UNION
         SELECT child.id FROM api_tokens child JOIN tree ON child.issued_by_token_id = tree.id
     ) SELECT id FROM tree)";

/// The condition for every token of the account `?1` and everything those made, also for other
/// accounts.
const OF_ACCOUNT: &str = "t.id IN (WITH RECURSIVE tree(id) AS (
         SELECT id FROM api_tokens WHERE user_id = ?1
         UNION
         SELECT child.id FROM api_tokens child JOIN tree ON child.issued_by_token_id = tree.id
     ) SELECT id FROM tree)";

/// A token row as SQLite returns it, before its values are checked.
struct RawToken {
    id: i64,
    name: String,
    prefix: String,
    scopes: String,
    expires_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
    last_used_at: Option<i64>,
    user_id: i64,
    login: String,
    kind: String,
    role: String,
    user_created_at: i64,
    issued_by: Option<i64>,
    owner_lacks_factor: bool,
}

/// Reads the columns of [`SELECT_TOKEN`].
fn raw(row: &Row<'_>) -> rusqlite::Result<RawToken> {
    Ok(RawToken {
        id: row.get(0)?,
        name: row.get(1)?,
        prefix: row.get(2)?,
        scopes: row.get(3)?,
        expires_at: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        last_used_at: row.get(7)?,
        user_id: row.get(8)?,
        login: row.get(9)?,
        kind: row.get(10)?,
        role: row.get(11)?,
        user_created_at: row.get(12)?,
        issued_by: row.get(13)?,
        owner_lacks_factor: row.get(14)?,
    })
}

impl RawToken {
    /// The token, with its scopes and its owner checked.
    fn into_token(self) -> Result<ApiToken, DbError> {
        let (scopes, unknown_scopes) = Scopes::parse_stored(self.scopes.split_whitespace());
        Ok(ApiToken {
            id: self.id,
            owner: user_from(
                self.user_id,
                self.login,
                &self.kind,
                &self.role,
                self.user_created_at,
            )?,
            name: self.name,
            prefix: self.prefix,
            scopes,
            unknown_scopes,
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            last_used_at: self.last_used_at,
            issued_by: self.issued_by,
            owner_lacks_factor: self.owner_lacks_factor,
        })
    }
}

/// One token by a condition on the joined rows (expired ones included).
fn read_token<P: Params>(
    conn: &Connection,
    condition: &str,
    values: P,
) -> Result<Option<ApiToken>, DbError> {
    conn.query_row(&format!("{SELECT_TOKEN} WHERE {condition}"), values, raw)
        .optional()?
        .map(RawToken::into_token)
        .transpose()
}

/// The tokens that meet a condition (expired ones too, unless it excludes them), by owner login
/// and name.
fn read_live_tokens<P: Params>(
    conn: &Connection,
    condition: &str,
    values: P,
) -> Result<Vec<ApiToken>, DbError> {
    let mut statement = conn.prepare(&format!(
        "{SELECT_TOKEN} WHERE {condition} ORDER BY u.login, t.name"
    ))?;
    let rows = statement.query_map(values, raw)?;
    let mut tokens = Vec::new();
    for row in rows {
        tokens.push(row?.into_token()?);
    }
    Ok(tokens)
}

/// The live tokens of an account, by name.
pub(crate) fn live_tokens_of(
    conn: &Connection,
    owner_id: i64,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    read_live_tokens(
        conn,
        "t.user_id = ?1 AND (t.expires_at IS NULL OR t.expires_at > ?2)",
        params![owner_id, now],
    )
}

/// The token of an owner with this name, expired or not.
fn read_named(conn: &Connection, owner_id: i64, name: &str) -> Result<Option<ApiToken>, DbError> {
    read_token(
        conn,
        "t.user_id = ?1 AND t.name = ?2",
        params![owner_id, name],
    )
}

/// Deletes every token of `tokens` and audits each one as `action` by `actor`.
fn delete_all(
    conn: &Transaction<'_>,
    tokens: &[ApiToken],
    actor: Option<&str>,
    action: &str,
    now: i64,
) -> Result<(), DbError> {
    for token in tokens {
        let _rows = conn.execute("DELETE FROM api_tokens WHERE id = ?1", [token.id])?;
        audit(conn, now, actor, action, TOKEN_KIND, &token.id.to_string())?;
    }
    Ok(())
}

/// The live ones of `tokens`.
fn live_of(tokens: Vec<ApiToken>, now: i64) -> Vec<ApiToken> {
    tokens
        .into_iter()
        .filter(|token| !token.is_expired(now))
        .collect()
}

/// Deletes an expired token and everything made by it, and audits each one as `token.expired`
/// (a child lies within its issuer, so it expires no later: one that does not, because its
/// expiry was lifted by a change the issuer's limit did not bind, goes with it, audited, rather
/// than by the foreign key's cascade without a trace). Returns the tokens deleted.
fn drop_expired(
    conn: &Transaction<'_>,
    token: &ApiToken,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let mut tree = vec![token.clone()];
    tree.extend(read_live_tokens(conn, DESCENDANTS, [token.id])?);
    delete_all(conn, &tree, None, "token.expired", now)?;
    Ok(tree)
}

/// Revokes `root` and every token made by it, directly or through others, and audits each as
/// `token.revoked` by `actor` (the root first). Returns the live descendants: the ones an
/// answer lists.
fn revoke_tree(
    conn: &Transaction<'_>,
    root: &ApiToken,
    actor: Option<&str>,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let descendants = read_live_tokens(conn, DESCENDANTS, [root.id])?;
    delete_all(
        conn,
        std::slice::from_ref(root),
        actor,
        "token.revoked",
        now,
    )?;
    delete_all(conn, &descendants, actor, "token.revoked", now)?;
    revoke_invitations_by(conn, std::iter::once(root).chain(&descendants), actor, now)?;
    Ok(live_of(descendants, now))
}

/// Revokes every token of the account `user_id` and everything made by them (which may belong
/// to other accounts), each audited as `token.revoked` by `actor`. Returns the live ones, by
/// owner and name. Used by revoking all tokens of an account, deleting a service account,
/// redeeming a password reset and ending every session with the tokens.
pub(crate) fn revoke_account_tokens(
    conn: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let tree = read_live_tokens(conn, OF_ACCOUNT, [user_id])?;
    delete_all(conn, &tree, actor, "token.revoked", now)?;
    revoke_invitations_by(conn, &tree, actor, now)?;
    Ok(live_of(tree, now))
}

/// The invitations with the actor who made each. The action is written out, not a parameter: only so
/// can `SQLite` use the partial index on these rows (migration 0017) and not read the whole log (#399).
const INVITATION_CREATORS: &str = "SELECT i.id, a.actor FROM invitations i
     JOIN audit_log a ON a.kind = ?1 AND a.key = CAST(i.id AS TEXT)
     WHERE a.action = 'invitation.created'
     ORDER BY i.id";

/// Revokes the invitations that one of `tokens` created and that nobody has redeemed (#320), so
/// a token that is revoked or rotated leaves no way in behind it. The token that created an
/// invitation is the actor of the invitation's `invitation.created` audit row
/// (`user:<id>/token:<id>`, [`token_actor`]), which is written in the transaction that stores
/// the invitation and is kept longer than an invitation can live
/// ([`stuffcloud_core::audit::MIN_RETENTION_DAYS`]). Each revocation is audited as
/// `invitation.revoked` by `actor`.
fn revoke_invitations_by<'a, I>(
    conn: &Transaction<'_>,
    tokens: I,
    actor: Option<&str>,
    now: i64,
) -> Result<(), DbError>
where
    I: IntoIterator<Item = &'a ApiToken>,
{
    let creators: BTreeSet<String> = tokens
        .into_iter()
        .map(|token| token_actor(token.owner.id, token.id))
        .collect();
    let created: Vec<(i64, Option<String>)> = {
        let mut statement = conn.prepare(INVITATION_CREATORS)?;
        let rows = statement.query_map([INVITATION_KIND], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (id, creator) in created {
        if creator.is_some_and(|creator| creators.contains(&creator)) {
            let _rows = conn.execute("DELETE FROM invitations WHERE id = ?1", [id])?;
            audit(
                conn,
                now,
                actor,
                "invitation.revoked",
                INVITATION_KIND,
                &id.to_string(),
            )?;
        }
    }
    Ok(())
}

/// What a token with `scopes` of `owner` may do: its scopes within the owner's role as given
/// (the role as stored now, read in the same query as the token, #320). A `write` scope brings
/// the `read` of its area, as everywhere.
pub(crate) fn effective_scopes(owner: &User, scopes: &Scopes) -> Scopes {
    Scopes::of(effective(&Subject::Token {
        owner: Account {
            login: &owner.login,
            kind: owner.kind,
            role: owner.role,
        },
        scopes,
    }))
}

/// After a change of the role of the account `user_id` (#320): what each of its tokens may do
/// is its scopes within the new role, so every token one of them made that no longer lies
/// within that is revoked, with everything it made, also for other accounts, as if the token
/// had been narrowed ([`revoke_beyond`]). A higher role revokes nothing, except a child with a
/// scope this build does not know. Returns the live tokens that went.
pub(crate) fn narrow_account_tokens(
    conn: &Transaction<'_>,
    user_id: i64,
    actor: Option<&str>,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let mut revoked = Vec::new();
    for token in read_live_tokens(conn, "t.user_id = ?1", [user_id])? {
        let may = effective_scopes(&token.owner, &token.scopes);
        revoked.extend(revoke_beyond(
            conn,
            token.id,
            &may,
            token.expires_at,
            actor,
            now,
        )?);
    }
    Ok(revoked)
}

/// Whether `token` holds a scope that the role of `owner` does not allow, or one this build does not
/// know: it sleeps, and a higher role would wake it.
fn reaches_beyond(owner: &User, token: &ApiToken) -> bool {
    let may = effective_scopes(owner, &token.scopes);
    token.unknown_scopes || !within_issuer(&may, None, &token.scopes, None)
}

/// The live tokens of `before` that may do more with the role of `after`, the same account: a higher role
/// gives them back the scopes the lower one held back.
fn woken_tokens(
    conn: &Connection,
    before: &User,
    after: &User,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let mut tokens = read_live_tokens(conn, "t.user_id = ?1", [before.id])?;
    tokens.retain(|token| {
        let [had, has] = [before, after].map(|owner| effective_scopes(owner, &token.scopes));
        !token.is_expired(now) && !within_issuer(&had, None, &has, None)
    });
    Ok(tokens)
}

/// The login names of the service accounts to look at when an admin may have leaked: those with more
/// than the role `user`, and those with a live token beyond their role (#399, #414), in order.
pub(crate) fn service_accounts_to_check(
    conn: &Connection,
    now: i64,
) -> Result<Vec<String>, DbError> {
    let mut statement =
        conn.prepare("SELECT login FROM users WHERE kind = 'service' AND role <> 'user'")?;
    let mut logins = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<BTreeSet<String>, _>>()?;
    let asleep = read_live_tokens(conn, "u.kind = 'service' AND u.role = 'user'", [])?
        .into_iter()
        .filter(|token| !token.is_expired(now) && reaches_beyond(&token.owner, token));
    logins.extend(asleep.map(|token| token.owner.login));
    Ok(logins.into_iter().collect())
}

/// Revokes the own tokens of `user` that hold a scope beyond the role it had or beyond `role`, the
/// one it has now, with everything they made (#388). A stored scope beyond the role is asleep, and a
/// later promotion would wake it: a token that leaked, and was the reason to take the role away,
/// would be an admin's again. The role before counts for tokens a demotion left behind when this rule
/// did not exist. Only for a person: the role of a service account is configuration, and its
/// tokens sleep (ADR 0025). Returns the live tokens that went.
pub(crate) fn revoke_own_beyond(
    conn: &Transaction<'_>,
    user: &User,
    role: Role,
    actor: Option<&str>,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let mut revoked = Vec::new();
    if user.kind != UserKind::Person {
        return Ok(revoked);
    }
    let names: Vec<String> = read_live_tokens(conn, "t.user_id = ?1", [user.id])?
        .into_iter()
        .map(|token| token.name)
        .collect();
    for name in names {
        // One of the tokens before may have made this one, and taken it along.
        let Some(token) = read_named(conn, user.id, &name)? else {
            continue;
        };
        let beyond = [user.role, role].into_iter().any(|role| {
            let owner = User {
                role,
                ..user.clone()
            };
            reaches_beyond(&owner, &token)
        });
        if !beyond {
            continue;
        }
        let descendants = revoke_tree(conn, &token, actor, now)?;
        if !token.is_expired(now) {
            revoked.push(token);
        }
        revoked.extend(descendants);
    }
    Ok(revoked)
}

/// Revokes the children of the token `token_id` that no longer lie within what it may do now,
/// `scopes` and `expires_at` (after it was narrowed: fewer scopes, an earlier expiry, or a lower
/// role of its owner), with everything those made. A child with a scope this build does not know
/// goes too: it may hold what its issuer has just lost. Returns the live tokens that went, each child
/// before its own descendants.
fn revoke_beyond(
    conn: &Transaction<'_>,
    token_id: i64,
    scopes: &Scopes,
    expires_at: Option<i64>,
    actor: Option<&str>,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let mut revoked = Vec::new();
    for child in read_live_tokens(conn, "t.issued_by_token_id = ?1", [token_id])? {
        if !child.unknown_scopes
            && within_issuer(scopes, expires_at, &child.scopes, child.expires_at)
        {
            continue;
        }
        let descendants = revoke_tree(conn, &child, actor, now)?;
        if !child.is_expired(now) {
            revoked.push(child);
        }
        revoked.extend(descendants);
    }
    Ok(revoked)
}

/// The live row of the token that sends a write, selected by its id and the hash of the secret
/// the request authenticated with: `None` when it was revoked, rotated or has expired since
/// (#317). The same query reads its owner's role as stored now ([`within_acting`], #320).
pub(crate) fn acting_row(
    conn: &Connection,
    acting: &ActingToken,
    now: i64,
) -> Result<Option<ApiToken>, DbError> {
    Ok(read_token(
        conn,
        "t.id = ?1 AND t.token_hash = ?2",
        params![acting.id, &acting.hash[..]],
    )?
    .filter(|token| !token.is_expired(now)))
}

/// Whether the token `target` is the token `acting` itself or one it made, directly or through
/// others (#317).
fn in_subtree(conn: &Connection, acting: i64, target: i64) -> Result<bool, DbError> {
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM api_tokens t
                            WHERE t.id = ?2 AND (t.id = ?1 OR {DESCENDANTS}))"
        ),
        params![acting, target],
        |row| row.get(0),
    )?)
}

/// Whether a token with `scopes` and `expires_at` lies within the acting token's row `issuer`:
/// within what it may do now, its scopes within its owner's role as read with the row, so a role
/// lowered after the request was authenticated grants nothing beyond it (#320). No row: no
/// token sends the write, nothing to bound.
fn within_acting(issuer: Option<&ApiToken>, scopes: &Scopes, expires_at: Option<i64>) -> bool {
    issuer.is_none_or(|row| {
        within_issuer(
            &effective_scopes(&row.owner, &row.scopes),
            row.expires_at,
            scopes,
            expires_at,
        )
    })
}

/// What happened to a token that a person is told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum News {
    Created,
    Changed,
}

impl News {
    /// The kind for a token of `owner`: one of a service account is none of the person's own (ADR 0046).
    const fn of(self, owner: &User) -> SignInChange {
        match (self, owner.kind) {
            (Self::Created, UserKind::Person) => SignInChange::ApiTokenCreated,
            (Self::Changed, UserKind::Person) => SignInChange::ApiTokenChanged,
            (Self::Created, UserKind::Service) => SignInChange::ServiceTokenCreated,
            (Self::Changed, UserKind::Service) => SignInChange::ServiceTokenChanged,
        }
    }
}

/// What a person is told of a write of a token (ADR 0042): a new one, or one that may do more or lives longer
/// than before. Less is no news.
fn news(previous: Option<&ApiToken>, fields: &TokenFields) -> Option<News> {
    let Some(old) = previous else {
        return Some(News::Created);
    };
    let within = within_issuer(
        &old.scopes,
        old.expires_at,
        &fields.scopes,
        fields.expires_at,
    );
    (!within).then_some(News::Changed)
}

/// The live token of an owner with this name; an expired one counts as none and stays for the purge
/// or the next create. So an operation that finds nothing changes nothing: with the expired token
/// would go what it made, and a child whose expiry was lifted still works (#357).
fn find_live_named(
    conn: &Connection,
    owner_id: i64,
    name: &str,
    now: i64,
) -> Result<Option<ApiToken>, DbError> {
    Ok(read_named(conn, owner_id, name)?.filter(|token| !token.is_expired(now)))
}

/// Makes room for a write of the token of an owner with this name: returns the live one; an expired
/// one is deleted (inside the caller's write transaction) and counts as none. The live tokens that
/// went with it are added to `lost`.
fn free_name(
    conn: &Transaction<'_>,
    owner_id: i64,
    name: &str,
    now: i64,
    lost: &mut Vec<ApiToken>,
) -> Result<Option<ApiToken>, DbError> {
    match read_named(conn, owner_id, name)? {
        Some(token) if token.is_expired(now) => {
            lost.extend(live_of(drop_expired(conn, &token, now)?, now));
            Ok(None)
        }
        other => Ok(other),
    }
}

/// Deletes the tokens `ids`, which have expired at `now`, each with what it made
/// ([`drop_expired`]); one that went with an earlier one (its issuer) is gone already. Returns the
/// tokens deleted.
fn drop_all_expired(
    conn: &Transaction<'_>,
    ids: &[i64],
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let mut deleted = Vec::new();
    for id in ids {
        if let Some(token) = read_token(conn, "t.id = ?1", [id])? {
            deleted.extend(drop_expired(conn, &token, now)?);
        }
    }
    Ok(deleted)
}

/// Deletes the expired tokens of an account before one is created (#337), except those that
/// `sender`, the token that sends the write, descends from: a sender outlives its issuer when a
/// session lifted its expiry, and it works until the purge finds the issuer. Any other token that
/// outlives its issuer that way goes with it; returns those, because the answer of the create has
/// to name them (#348).
fn make_room(
    conn: &Transaction<'_>,
    owner_id: i64,
    sender: Option<&ApiToken>,
    now: i64,
) -> Result<Vec<ApiToken>, DbError> {
    let expired: Vec<i64> = {
        let mut statement =
            conn.prepare("SELECT id FROM api_tokens WHERE user_id = ?1 AND expires_at <= ?2")?;
        let rows = statement.query_map([owner_id, now], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut gone = Vec::new();
    for id in expired {
        let above_sender = match sender {
            None => false,
            Some(sender) => in_subtree(conn, id, sender.id)?,
        };
        if !above_sender {
            gone.push(id);
        }
    }
    Ok(live_of(drop_all_expired(conn, &gone, now)?, now))
}

/// How many rows an account has, expired ones included ([`make_room`] ran before).
fn count_tokens(conn: &Connection, owner_id: i64) -> Result<usize, DbError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM api_tokens WHERE user_id = ?1",
        [owner_id],
        |row| row.get(0),
    )?;
    usize::try_from(count).map_err(|_negative| DbError::Corrupt("negative count"))
}

/// Inserts a token and audits it as `token.created` by `actor`.
fn insert_token(
    conn: &Transaction<'_>,
    owner: &User,
    name: &str,
    fields: &TokenFields,
    secret: &IssuedSecret,
    actor: Option<&str>,
    now: i64,
) -> Result<ApiToken, DbError> {
    let _rows = conn.execute(
        "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, expires_at,
                                 created_at, updated_at, issued_by_token_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
        params![
            owner.id,
            name,
            &secret.hash[..],
            secret.prefix,
            scope_text(&fields.scopes),
            fields.expires_at,
            now,
            fields.issued_by.map(|by| by.id)
        ],
    )?;
    let id = conn.last_insert_rowid();
    audit(
        conn,
        now,
        actor,
        "token.created",
        TOKEN_KIND,
        &id.to_string(),
    )?;
    Ok(ApiToken {
        id,
        owner: owner.clone(),
        name: name.to_owned(),
        prefix: secret.prefix.clone(),
        scopes: fields.scopes.clone(),
        unknown_scopes: false,
        expires_at: fields.expires_at,
        created_at: now,
        updated_at: now,
        last_used_at: None,
        issued_by: fields.issued_by.map(|by| by.id),
        owner_lacks_factor: lacks_factor(conn, owner.id)?,
    })
}

/// A service account by login name (`None`: no account, or a person).
fn read_service(conn: &Connection, login: &Login) -> Result<Option<User>, DbError> {
    Ok(read_record(conn, &Identifier::Login(login.clone()))?
        .map(|record| record.user)
        .filter(|user| user.kind == UserKind::Service))
}

/// Inserts a service account and audits it as `user.created` by `actor`.
fn insert_service(
    conn: &Transaction<'_>,
    login: &Login,
    role: Role,
    actor: Option<&str>,
    now: i64,
) -> Result<User, DbError> {
    let _rows = conn.execute(
        "INSERT INTO users (login, kind, role, created_at, updated_at)
         VALUES (?1, 'service', ?2, ?3, ?3)",
        params![login.as_str(), role.as_str(), now],
    )?;
    let id = conn.last_insert_rowid();
    audit(conn, now, actor, "user.created", USER_KIND, &id.to_string())?;
    Ok(User {
        id,
        login: login.as_str().to_owned(),
        kind: UserKind::Service,
        role,
        created_at: now,
    })
}

/// Whether the last use of a token is due to be recorded at `now`.
fn use_due(last_used_at: Option<i64>, now: i64) -> bool {
    last_used_at.is_none_or(|at| touch_due(at, now))
}

impl Database {
    /// Records `news` for the person who is told of a write of a token of `owner`, if there is one.
    fn tell(
        &self,
        tx: &Transaction<'_>,
        owner: &User,
        news: News,
        now: i64,
    ) -> Result<(), DbError> {
        match self.person_to_tell(tx, owner)? {
            Some(person) => record_change(tx, person, news.of(owner), now),
            None => Ok(()),
        }
    }

    /// A live token of an owner by name (`None`: none, or expired).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn token(&self, owner_id: i64, name: &str, now: i64) -> Result<Option<ApiToken>, DbError> {
        find_live_named(&*self.lock()?, owner_id, name, now)
    }

    /// The live tokens of an account, by name.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn tokens_of(&self, owner_id: i64, now: i64) -> Result<Vec<ApiToken>, DbError> {
        live_tokens_of(&*self.lock()?, owner_id, now)
    }

    /// The live tokens of every account, by owner login and name.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn all_tokens(&self, now: i64) -> Result<Vec<ApiToken>, DbError> {
        read_live_tokens(
            &*self.lock()?,
            "t.expires_at IS NULL OR t.expires_at > ?1",
            [now],
        )
    }

    /// Creates a token with `secret`, or changes the scopes and expiry of the existing one (the
    /// secret is then not used), idempotently: the same fields change nothing, not even a
    /// timestamp (unless the row holds a scope this build does not know: the write drops it and
    /// counts as a change). An expired token of the name is deleted first, so the write creates a
    /// new one. Who may issue what is decided before (`stuffcloud_core::api_token::check_grant`).
    /// A create records [`TokenFields::issued_by`]; a change that narrows the token revokes the
    /// children that exceed it (and what they made), listed in [`WrittenToken::revoked`].
    /// When a token sends the write, the transaction selects it by id and secret hash
    /// ([`TokenWrite::IssuerGone`]), changes an existing token only when it is that token or one
    /// it made ([`TokenWrite::ForeignToken`]) and writes only fields within it as it is now
    /// ([`TokenWrite::BeyondIssuer`]) (#317).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. A failed
    /// precondition, a full account, an unknown owner and a refused issuing token are
    /// outcomes.
    pub fn put_token(
        &self,
        owner_id: i64,
        name: &str,
        fields: &TokenFields,
        secret: &IssuedSecret,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<TokenWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(owner) = read_user(&tx, owner_id)? else {
            return Ok(TokenWrite::UnknownOwner);
        };
        if is_disabled(&tx, owner_id)? {
            return Ok(TokenWrite::OwnerDisabled);
        }
        // Before the issuer is read: an expired token of the name takes everything it made with
        // it, and the token that sends the write may be one of those.
        let mut revoked = Vec::new();
        let previous = free_name(&tx, owner_id, name, ctx.now, &mut revoked)?;
        let issuer = match &fields.issued_by {
            None => None,
            Some(acting) => match acting_row(&tx, acting, ctx.now)? {
                None => return Ok(TokenWrite::IssuerGone),
                found => found,
            },
        };
        if let (Some(row), Some(old)) = (&issuer, &previous)
            && !in_subtree(&tx, row.id, old.id)?
        {
            return Ok(TokenWrite::ForeignToken);
        }
        if !within_acting(issuer.as_ref(), &fields.scopes, fields.expires_at) {
            return Ok(TokenWrite::BeyondIssuer);
        }
        let current_tag = previous.as_ref().and_then(ApiToken::entity_tag);
        if !preconditions.allow(current_tag.as_ref()) {
            return Ok(TokenWrite::PreconditionFailed);
        }
        let actor = ctx.actor.as_deref();
        let (change, current) = match &previous {
            Some(old)
                if old.scopes == fields.scopes
                    && old.expires_at == fields.expires_at
                    && !old.unknown_scopes =>
            {
                (Change::Unchanged, old.clone())
            }
            Some(old) => {
                let _rows = tx.execute(
                    "UPDATE api_tokens SET scopes = ?1, expires_at = ?2, updated_at = ?3
                     WHERE id = ?4",
                    params![
                        scope_text(&fields.scopes),
                        fields.expires_at,
                        ctx.now,
                        old.id
                    ],
                )?;
                audit(
                    &tx,
                    ctx.now,
                    actor,
                    "token.updated",
                    TOKEN_KIND,
                    &old.id.to_string(),
                )?;
                // What the token may do now is its new scopes within its owner's role.
                revoked = revoke_beyond(
                    &tx,
                    old.id,
                    &effective_scopes(&owner, &fields.scopes),
                    fields.expires_at,
                    actor,
                    ctx.now,
                )?;
                (
                    Change::Updated,
                    ApiToken {
                        scopes: fields.scopes.clone(),
                        unknown_scopes: false,
                        expires_at: fields.expires_at,
                        updated_at: ctx.now,
                        ..old.clone()
                    },
                )
            }
            None => {
                revoked.extend(make_room(&tx, owner_id, issuer.as_ref(), ctx.now)?);
                if count_tokens(&tx, owner_id)? >= MAX_TOKENS_PER_ACCOUNT {
                    return Ok(TokenWrite::LimitReached);
                }
                let created = insert_token(&tx, &owner, name, fields, secret, actor, ctx.now)?;
                (Change::Created, created)
            }
        };
        if let Some(news) = news(previous.as_ref(), fields) {
            self.tell(&tx, &owner, news, ctx.now)?;
        }
        finish(tx, ctx.dry_run)?;
        Ok(TokenWrite::Written(Box::new(WrittenToken {
            change,
            previous,
            current,
            revoked,
        })))
    }

    /// Gives a live token a new secret: the old one stops working with the commit. Its scopes,
    /// expiry and entity tag stay; its last use is forgotten (the new secret was never used).
    /// A stored scope this build does not know goes: whoever gets the new secret was checked only
    /// against the scopes that are known.
    /// The tokens it made, and what those made, are revoked with the rotation: a rotation is
    /// what a leaked secret is answered with, and a thief's children would outlive it. So are
    /// the invitations they created and nobody redeemed (#320).
    /// `acting`: the API token that sends the rotation, if one does; it rotates only itself and
    /// the tokens it made, and only while it still has the secret the request authenticated
    /// with and the token lies within it (#317).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn rotate_token(
        &self,
        owner_id: i64,
        name: &str,
        secret: &IssuedSecret,
        acting: Option<&ActingToken>,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<TokenRotate, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let issuer = match acting {
            None => None,
            Some(acting) => match acting_row(&tx, acting, ctx.now)? {
                None => return Ok(TokenRotate::IssuerGone),
                found => found,
            },
        };
        let Some(token) = find_live_named(&tx, owner_id, name, ctx.now)? else {
            return Ok(TokenRotate::NotFound);
        };
        if let Some(row) = &issuer
            && !in_subtree(&tx, row.id, token.id)?
        {
            return Ok(TokenRotate::ForeignToken);
        }
        if !within_acting(issuer.as_ref(), &token.scopes, token.expires_at) {
            return Ok(TokenRotate::BeyondIssuer);
        }
        if !preconditions.allow(token.entity_tag().as_ref()) {
            return Ok(TokenRotate::PreconditionFailed);
        }
        let _rows = tx.execute(
            "UPDATE api_tokens SET token_hash = ?1, prefix = ?2, updated_at = ?3,
                                   last_used_at = NULL, scopes = ?4
             WHERE id = ?5",
            params![
                &secret.hash[..],
                secret.prefix,
                ctx.now,
                scope_text(&token.scopes),
                token.id
            ],
        )?;
        let actor = ctx.actor.as_deref();
        audit(
            &tx,
            ctx.now,
            actor,
            "token.rotated",
            TOKEN_KIND,
            &token.id.to_string(),
        )?;
        self.tell(&tx, &token.owner, News::Changed, ctx.now)?;
        let descendants = read_live_tokens(&tx, DESCENDANTS, [token.id])?;
        delete_all(&tx, &descendants, actor, "token.revoked", ctx.now)?;
        // A rotation answers a leaked secret: what the old secret invited goes too (#320).
        revoke_invitations_by(
            &tx,
            std::iter::once(&token).chain(&descendants),
            actor,
            ctx.now,
        )?;
        finish(tx, ctx.dry_run)?;
        Ok(TokenRotate::Rotated {
            token: Box::new(ApiToken {
                prefix: secret.prefix.clone(),
                unknown_scopes: false,
                updated_at: ctx.now,
                last_used_at: None,
                ..token
            }),
            revoked: live_of(descendants, ctx.now),
        })
    }

    /// Revokes a live token: its row is deleted, so its secret is refused from the next request
    /// on. The tokens it made, and what those made, are revoked with it, and the invitations
    /// they created and nobody redeemed (#320).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn revoke_token(
        &self,
        owner_id: i64,
        name: &str,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<TokenRevoke, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(token) = find_live_named(&tx, owner_id, name, ctx.now)? else {
            return Ok(TokenRevoke::NotFound);
        };
        if !preconditions.allow(token.entity_tag().as_ref()) {
            return Ok(TokenRevoke::PreconditionFailed);
        }
        let descendants = revoke_tree(&tx, &token, ctx.actor.as_deref(), ctx.now)?;
        finish(tx, ctx.dry_run)?;
        Ok(TokenRevoke::Revoked {
            token: Box::new(token),
            descendants,
        })
    }

    /// Revokes every token of an account, and everything those made (which may belong to other
    /// accounts): "revoke all tokens of an account" (own account, or an admin for any). Expired
    /// tokens go too. A dry run reports and changes nothing.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`]. An unknown account
    /// is an outcome.
    pub fn revoke_all_tokens(
        &self,
        owner_id: i64,
        ctx: &WriteContext,
    ) -> Result<TokenRevokeAll, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        if read_user(&tx, owner_id)?.is_none() {
            return Ok(TokenRevokeAll::UnknownOwner);
        }
        let revoked = revoke_account_tokens(&tx, owner_id, ctx.actor.as_deref(), ctx.now)?;
        finish(tx, ctx.dry_run)?;
        Ok(TokenRevokeAll::Revoked(revoked))
    }

    /// Ends every session of an account in one transaction with what goes `along`: "log out everywhere". `who` has the audit actor of the
    /// session events and the one of the revocations and of the links that ended (#299).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn sign_out_everywhere(
        &self,
        user_id: i64,
        along: Along,
        who: (Option<&str>, Option<&str>),
        now: i64,
    ) -> Result<SignedOut, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let ended = sign_out_in(&tx, user_id, along, who, now)?;
        tx.commit()?;
        Ok(ended)
    }

    /// Looks a token up by the hash of its secret at `now`. A valid token's use is recorded at
    /// most every [`crate::TOUCH_INTERVAL_MS`]; an unknown or expired one writes nothing, so a client
    /// that sends random or old tokens cannot make the server write. One that waits because the last login of its
    /// owner through the provider lies in the future writes once: that login is forgotten (ADR 0081).
    ///
    /// Recording the use is best effort (#306): when that write fails, the token is valid all the
    /// same, its `last_used_at` stays as it was and the next lookup tries again. While another
    /// process holds the write lock it fails at once: every request needs this connection, and
    /// each would wait up to [`crate::BUSY_TIMEOUT`] in turn (#337). Every write that has to happen waits.
    /// [`Database::find_token_noting`] says what went wrong.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`] when the token cannot be
    /// read.
    pub fn find_token(&self, hash: &TokenHash, now: i64) -> Result<TokenLookup, DbError> {
        self.find_token_noting(hash, now, |_unrecorded| {})
    }

    /// [`Database::find_token`], and `unrecorded` gets the error of a use that could not be
    /// written down (this crate logs nothing itself).
    ///
    /// # Errors
    ///
    /// As [`Database::find_token`].
    pub fn find_token_noting<F>(
        &self,
        hash: &TokenHash,
        now: i64,
        unrecorded: F,
    ) -> Result<TokenLookup, DbError>
    where
        F: FnOnce(&DbError),
    {
        let mut conn = self.lock()?;
        let Some(token) = read_token(&conn, "t.token_hash = ?1", [&hash[..]])? else {
            return Ok(TokenLookup::Unknown);
        };
        if token.is_expired(now) {
            return Ok(TokenLookup::Expired);
        }
        if let Some(access) = access_of(&conn, token.owner.id)?.filter(|access| access.is_over(now))
        {
            if access.is_ahead(now) {
                // When it fails the token waits all the same, and the next look-up or the cleaning does it.
                let _tried = without_waiting(&mut conn, |conn| {
                    Ok(conn.execute(FORGET_FUTURE_LOGIN, [token.owner.id, latest_start(now)])?)
                })?;
            }
            return Ok(TokenLookup::Waiting(token));
        }
        if !use_due(token.last_used_at, now) {
            return Ok(TokenLookup::Active(token));
        }
        let recorded = without_waiting(&mut conn, |conn| {
            Ok(conn.execute(
                "UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2",
                params![now, token.id],
            )?)
        })?;
        if let Err(error) = recorded {
            unrecorded(&error);
            return Ok(TokenLookup::Active(token));
        }
        Ok(TokenLookup::Active(ApiToken {
            last_used_at: Some(now),
            ..token
        }))
    }

    /// The hashes of the secrets of every token that is live at `now`. The `app` crate asks it when
    /// somebody guesses tokens from an address, to tell the live tokens behind the same address
    /// from the guesses without a lookup for each (#300); it never decides that a token is valid.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn live_token_hashes(&self, now: i64) -> Result<HashSet<TokenHash>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT token_hash FROM api_tokens WHERE expires_at IS NULL OR expires_at > ?1",
        )?;
        let rows = statement.query_map([now], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Deletes up to [`PURGE_BATCH`] tokens that have expired at `now` and what they made (a child
    /// that outlives its issuer goes with it), one `token.expired` row each; returns how many
    /// tokens were deleted, 0 when none is left. The periodic purge calls it until then: each call
    /// is a transaction of its own, so others get the connection in between (#337).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`] or [`DbError::Poisoned`].
    pub fn purge_expired_api_tokens(&self, now: i64) -> Result<usize, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let expired: Vec<i64> = {
            let mut statement = tx.prepare(
                "SELECT id FROM api_tokens WHERE expires_at IS NOT NULL AND expires_at <= ?1
                 ORDER BY id LIMIT ?2",
            )?;
            let batch = i64::try_from(PURGE_BATCH).unwrap_or(i64::MAX);
            let rows = statement.query_map([now, batch], |row| row.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        let deleted = drop_all_expired(&tx, &expired, now)?;
        tx.commit()?;
        Ok(deleted.len())
    }

    /// Revokes the token whose secret has the hash `hash`, because that secret is publicly known
    /// (#337): with everything it made and the invitations of all of them, like every revocation.
    /// The audit row `token.known_secret` before the `token.revoked` ones says why. Returns the
    /// token and how many live ones went with it; `None` when no token has the secret.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn revoke_known_secret(
        &self,
        hash: &TokenHash,
        now: i64,
    ) -> Result<Option<(ApiToken, usize)>, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(token) = read_token(&tx, "t.token_hash = ?1", [&hash[..]])? else {
            return Ok(None);
        };
        audit(
            &tx,
            now,
            None,
            "token.known_secret",
            TOKEN_KIND,
            &token.id.to_string(),
        )?;
        let descendants = revoke_tree(&tx, &token, None, now)?;
        tx.commit()?;
        Ok(Some((token, descendants.len())))
    }

    /// A service account by login name (`None`: no account, or a person).
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn service_account(&self, login: &Login) -> Result<Option<User>, DbError> {
        read_service(&*self.lock()?, login)
    }

    /// Every service account, by login name.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn service_accounts(&self) -> Result<Vec<User>, DbError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, login, kind, role, created_at FROM users WHERE kind = 'service'
             ORDER BY login",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        let mut accounts = Vec::new();
        for row in rows {
            let (id, login, kind, role, created_at) = row?;
            accounts.push(user_from(id, login, &kind, &role, created_at)?);
        }
        Ok(accounts)
    }

    /// Creates a service account with `role`, or changes the role of the existing one,
    /// idempotently. A lower role takes effect at the next request of each of its tokens (a
    /// token never exceeds its owner's role), and in the same transaction every token one of
    /// them made beyond what it may do now is revoked, with what that made, also for other
    /// accounts (listed in `revoked` of [`ServiceWrite::Written`], #320). With a role below admin
    /// the invitations it made go (#388). A higher role gives its tokens back the scopes the lower one
    /// held back (listed in `woken`), and the person whose session or token gave the role is told of it
    /// (ADR 0046): those tokens may do more than that token, and outlive it. A person's login name is refused.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn put_service_account(
        &self,
        login: &Login,
        role: Role,
        preconditions: &Preconditions,
        ctx: &WriteContext,
    ) -> Result<ServiceWrite, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let existing =
            read_record(&tx, &Identifier::Login(login.clone()))?.map(|record| record.user);
        if existing
            .as_ref()
            .is_some_and(|user| user.kind == UserKind::Person)
        {
            return Ok(ServiceWrite::PersonExists);
        }
        let current_tag = existing
            .as_ref()
            .and_then(|user| EntityTag::strong(&service_account_etag(user)).ok());
        if !preconditions.allow(current_tag.as_ref()) {
            return Ok(ServiceWrite::PreconditionFailed);
        }
        let actor = ctx.actor.as_deref();
        let (mut revoked, mut woken) = (Vec::new(), Vec::new());
        let mut hosting = HostingMoves::default();
        let served = |tx: &Connection| {
            existing
                .as_ref()
                .map_or(Ok(0), |user| served_sites(tx, user.id))
        };
        let served_before = served(&tx)?;
        let (change, current) = match &existing {
            Some(old) if old.role == role => (Change::Unchanged, old.clone()),
            Some(old) => {
                let _rows = tx.execute(
                    "UPDATE users SET role = ?1, updated_at = ?2 WHERE id = ?3",
                    params![role.as_str(), ctx.now, old.id],
                )?;
                restart_grace_of_account(&tx, old.id)?;
                audit_role(&tx, old, role, actor, ctx.now)?;
                hosting = follow_role(&tx, old.id, actor, ctx.now)?;
                if role != Role::Admin {
                    revoke_own_invitations(&tx, old.id, actor, ctx.now)?;
                }
                revoked = narrow_account_tokens(&tx, old.id, actor, ctx.now)?;
                let current = User {
                    role,
                    ..old.clone()
                };
                woken = woken_tokens(&tx, old, &current, ctx.now)?;
                for token in &woken {
                    let id = token.id.to_string();
                    audit(&tx, ctx.now, actor, "token.woken", TOKEN_KIND, &id)?;
                }
                if !woken.is_empty()
                    && let Some(person) = self.person_acting(&tx)?
                {
                    record_change(&tx, person, SignInChange::ServiceTokenChanged, ctx.now)?;
                }
                (Change::Updated, current)
            }
            None => (
                Change::Created,
                insert_service(&tx, login, role, actor, ctx.now)?,
            ),
        };
        // Days that were used up before take the sites offline, or bring them back, at once. And the same request once more must
        // not say "done" while one of them stays.
        let about_sites = served(&tx)? != served_before
            || (change == Change::Unchanged && owns_sites(&tx, current.id)?);
        finish(tx, ctx.dry_run)?;
        if about_sites {
            answers_for_routes(ctx);
        }
        Ok(ServiceWrite::Written {
            change,
            previous: existing,
            current,
            revoked,
            woken,
            hosting: Box::new(hosting),
        })
    }

    /// Deletes a service account and with it every token it holds, unless it has sites. A site made at
    /// the same moment is either found here or refused, because its account is gone: both are write
    /// transactions. While nobody deletes files (`files`) it also stays until those of its deleted sites are gone.
    ///
    /// # Errors
    ///
    /// [`DbError::Sqlite`], [`DbError::Corrupt`] or [`DbError::Poisoned`].
    pub fn delete_service_account(
        &self,
        login: &Login,
        preconditions: &Preconditions,
        files: SiteFiles,
        ctx: &WriteContext,
    ) -> Result<ServiceDelete, DbError> {
        let mut conn = self.lock()?;
        let tx = self.begin(&mut conn)?;
        let Some(account) = read_service(&tx, login)? else {
            return Ok(ServiceDelete::NotFound);
        };
        let tag = EntityTag::strong(&service_account_etag(&account)).ok();
        if !preconditions.allow(tag.as_ref()) {
            return Ok(ServiceDelete::PreconditionFailed);
        }
        if let Some(found) = stranded_by_account(&tx, account.id)? {
            return Ok(ServiceDelete::Stranded(found));
        }
        if files == SiteFiles::Stay && files_wait_of(&tx, account.id)? {
            return Ok(ServiceDelete::FilesRemain);
        }
        let actor = ctx.actor.as_deref();
        // Its tokens, and what they made for other accounts, are revoked and audited one by one
        // before the account goes.
        let _revoked = revoke_account_tokens(&tx, account.id, actor, ctx.now)?;
        let _rows = tx.execute("DELETE FROM users WHERE id = ?1", [account.id])?;
        audit(
            &tx,
            ctx.now,
            actor,
            "user.deleted",
            USER_KIND,
            &account.id.to_string(),
        )?;
        finish(tx, ctx.dry_run)?;
        Ok(ServiceDelete::Deleted(account))
    }
}

/// Creates the bootstrap's service account (role `admin`) and its token inside the bootstrap's
/// transaction (SPEC 10.7).
pub(crate) fn insert_bootstrap_token(
    conn: &Transaction<'_>,
    token: &BootstrapToken<'_>,
    actor: &str,
    now: i64,
) -> Result<ApiToken, DbError> {
    let account = insert_service(conn, token.login, Role::Admin, Some(actor), now)?;
    insert_token(
        conn,
        &account,
        token.name,
        token.fields,
        token.secret,
        Some(actor),
        now,
    )
}

#[cfg(test)]
#[path = "tokens_tests.rs"]
mod tests;
