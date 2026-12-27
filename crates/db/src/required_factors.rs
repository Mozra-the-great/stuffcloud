//! Which accounts still lack the second factor that the settings group `second-factor` asks of them (#514, ADR 0077).
//!
//! An account lacks it when the group asks one of its role and **its password alone would log in**: it is a person with a
//! password and without a second step (`second_step_on` of [`crate::passkeys`]: an active authenticator app or a passkey).
//! Recovery codes are no factor of their own. Somebody who has no password logs in with a passkey or through the provider,
//! whose business a second factor is then.
//!
//! The answer is never stored. It is a part of the query that finds the session or the token of a request, and each write
//! transaction asks again ([`crate::caller`]), so the setting, a new role and a removed factor count for whoever is logged
//! in already. A group that nobody can read asks everybody: a damaged row must not switch the rule off.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use stuffcloud_core::required_factor::RequiredFactor;

use crate::DbError;

/// Whether the group asks a second factor of the account `u`. A row that is not there asks nobody.
macro_rules! asked {
    () => {
        "CASE coalesce((SELECT CASE WHEN json_valid(r.body)
                             THEN coalesce(json_extract(r.body, '$.required_for'), '') ELSE '' END
                        FROM resources r WHERE r.kind = 'settings' AND r.key = 'second-factor'), 'nobody')
              WHEN 'nobody' THEN 0
              WHEN 'administrators' THEN u.kind = 'person' AND u.role = 'admin'
              ELSE u.kind = 'person' END"
    };
}

/// Whether the account `u` has no second step after its password.
macro_rules! no_second_step {
    () => {
        "NOT EXISTS (SELECT 1 FROM credentials t
                     WHERE t.user_id = u.id AND t.kind = 'totp' AND t.confirmed_at IS NOT NULL)
         AND NOT EXISTS (SELECT 1 FROM passkeys k WHERE k.user_id = u.id)"
    };
}

/// Whether the account `u` has a password.
macro_rules! has_password {
    () => {
        "EXISTS (SELECT 1 FROM credentials w WHERE w.user_id = u.id AND w.kind = 'password')"
    };
}

/// The column of a query over `users u` that says whether the account lacks the factor it needs.
macro_rules! lacks_factor_column {
    () => {
        concat!(
            "(",
            $crate::required_factors::asked!(),
            " AND ",
            $crate::required_factors::has_password!(),
            " AND ",
            $crate::required_factors::no_second_step!(),
            ")"
        )
    };
}

pub(crate) use {asked, has_password, lacks_factor_column, no_second_step};

/// How many accounts a write of the group `second-factor` is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactorDemand {
    /// How many have to set one up before they can do anything else.
    pub to_set_up: u32,
    /// How many are asked, have none, and are left alone because they have no password: they log in through the provider,
    /// or not at all yet.
    pub without_password: u32,
}

/// Whether the account lacks the second factor it needs; `false` for one that does not exist.
pub(crate) fn lacks_factor(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn
        .query_row(
            concat!(
                "SELECT ",
                lacks_factor_column!(),
                " FROM users u WHERE u.id = ?1"
            ),
            [user_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// Whether the account needs a second factor, has it one or not: the settings ask it of a person with this role and a
/// password.
pub(crate) fn needs_factor(conn: &Connection, user_id: i64) -> Result<bool, DbError> {
    Ok(conn
        .query_row(
            concat!(
                "SELECT ",
                asked!(),
                " AND ",
                has_password!(),
                " FROM users u WHERE u.id = ?1"
            ),
            [user_id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// Whether the account behind a session lacks the factor it needs; `None` when the session with this id and the hash of its
/// token is gone.
pub(crate) fn session_lacks_factor(
    conn: &Connection,
    session_id: i64,
    token_hash: &[u8],
) -> Result<Option<bool>, DbError> {
    Ok(conn
        .query_row(
            concat!(
                "SELECT ",
                lacks_factor_column!(),
                " FROM sessions s JOIN users u ON u.id = s.user_id
                 WHERE s.id = ?1 AND s.token_hash = ?2"
            ),
            params![session_id, token_hash],
            |row| row.get(0),
        )
        .optional()?)
}

/// What the resource `kind`/`key`, as it is written now, asks of the accounts; `None` for every other resource than the
/// group `second-factor`.
pub(crate) fn factor_demand(
    tx: &Transaction<'_>,
    (kind, key): (&str, &str),
) -> Result<Option<FactorDemand>, DbError> {
    if (kind, key) != ("settings", RequiredFactor::GROUP) {
        return Ok(None);
    }
    let demand = tx.query_row(
        concat!(
            "SELECT COUNT(*) FILTER (WHERE has_password), COUNT(*) FILTER (WHERE NOT has_password)
             FROM (SELECT ",
            has_password!(),
            " AS has_password FROM users u WHERE ",
            asked!(),
            " AND ",
            no_second_step!(),
            ")"
        ),
        [],
        |row| {
            Ok(FactorDemand {
                to_set_up: row.get(0)?,
                without_password: row.get(1)?,
            })
        },
    )?;
    Ok(Some(demand))
}

#[cfg(test)]
#[path = "required_factors_tests.rs"]
mod tests;
