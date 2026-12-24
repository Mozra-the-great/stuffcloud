//! The accounts of the provider that an account here is linked with (A-06, ADR 0043): the documents and the
//! operations, shared by the routes ([`crate::oidc_api`]) and the host commands.

use std::fmt;

use serde::Serialize;
use stuffcloud_db::{Database, Identity, IdentityUnlink, Rotation, User, WriteContext};
use utoipa::ToSchema;

use crate::auth::session_ended;
use crate::passkeys::is_usable;
use crate::problem::{Problem, ProblemKind};
use crate::resource::{WriteChange, rfc3339};

/// A linked account of the provider. Who it is there is not told: it is a name for machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IdentityDocument {
    /// The id here (also in the audit log).
    #[schema(example = "7")]
    pub id: String,
    /// The issuer that vouches for it.
    #[schema(example = "https://id.example.com/application/o/stuffcloud/")]
    pub issuer: String,
    /// Whether it logs in: only while the settings name this issuer.
    pub usable: bool,
    /// When it was linked (RFC 3339, UTC).
    pub created_at: String,
    /// When it last logged in (RFC 3339, UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_login_at: Option<String>,
}

/// `GET /api/v1/account/identities`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IdentityList {
    /// The linked accounts, oldest first.
    pub identities: Vec<IdentityDocument>,
}

/// The answer to a removal.
#[derive(Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct IdentityRemoved {
    /// What happened (or would, in a dry run).
    pub result: WriteChange,
    /// Whether nothing was changed because it was a dry run.
    pub dry_run: bool,
    /// Send this in the `X-CSRF-Token` header of every write from now on; the matching cookie is set
    /// by the answer. The CSRF token of the request no longer works. Absent in a dry run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub csrf_token: Option<String>,
}

/// Leaves the CSRF token out.
impl fmt::Debug for IdentityRemoved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdentityRemoved")
            .field("result", &self.result)
            .field("dry_run", &self.dry_run)
            .finish_non_exhaustive()
    }
}

/// The document of a linked account.
///
/// # Errors
///
/// An internal problem for a corrupt timestamp.
pub fn document(identity: Identity) -> Result<IdentityDocument, Problem> {
    Ok(IdentityDocument {
        id: identity.id.to_string(),
        usable: identity.usable,
        created_at: rfc3339(identity.created_at)?,
        last_login_at: identity.last_login_at.map(rfc3339).transpose()?,
        issuer: identity.issuer,
    })
}

/// The linked accounts of an account.
///
/// # Errors
///
/// 500 when the database fails.
pub fn list(db: &Database, user: &User) -> Result<IdentityList, Problem> {
    Ok(IdentityList {
        identities: db
            .identities(user.id)
            .map_err(|error| Problem::database(&error))?
            .into_iter()
            .map(document)
            .collect::<Result<_, _>>()?,
    })
}

fn not_found() -> Problem {
    Problem::with_detail(
        ProblemKind::NotFound,
        "the account is not linked with an account of the provider with this id",
    )
}

/// Removes the link `id`. `keep` is the session that stays, with its new tokens.
///
/// # Errors
///
/// 404, 409 (`last-login-method`), 500, and what [`Problem::database`] says when the caller is gone.
pub fn unlink(
    db: &Database,
    user: &User,
    id: &str,
    keep: Option<(i64, Rotation)>,
    ctx: &WriteContext,
    rp_id: Option<&str>,
) -> Result<IdentityRemoved, Problem> {
    // A text that is not the way we write an id is one nobody has.
    let id: i64 = id
        .parse()
        .ok()
        .filter(|number: &i64| number.to_string() == id)
        .ok_or_else(not_found)?;
    match db
        .unlink_identity(user.id, id, &|passkey| is_usable(passkey, rp_id), keep, ctx)
        .map_err(|error| Problem::database(&error))?
    {
        IdentityUnlink::Unlinked(_previous) => Ok(IdentityRemoved {
            result: WriteChange::Deleted,
            dry_run: ctx.dry_run,
            csrf_token: None,
        }),
        IdentityUnlink::Unknown => Err(not_found()),
        IdentityUnlink::LastLogin => Err(Problem::with_detail(
            ProblemKind::LastLoginMethod,
            "this is the only way left to log in: set a password (a reset link does it) or add a passkey first",
        )),
        IdentityUnlink::NoSession => Err(session_ended()),
    }
}
