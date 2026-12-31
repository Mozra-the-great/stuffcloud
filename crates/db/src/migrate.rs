//! Versioned schema migrations.
//!
//! Migrations are SQL files compiled into the binary ([`MIGRATIONS`]), numbered from 1 without
//! gaps. The runner records each applied migration with a SHA-256 checksum of its SQL in
//! `schema_migrations` and
//!
//! - applies the pending ones in order, each in its own transaction (a failing migration
//!   leaves the database at the previous version);
//! - refuses a database whose recorded checksum differs from the compiled SQL (an applied
//!   migration was edited) and one with a version this build does not know (a newer build
//!   ran against it; downgrades are not supported).

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::DbError;

/// One migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    /// Version, starting at 1, consecutive.
    pub version: u32,
    /// Short name for logs.
    pub name: &'static str,
    /// The SQL, run with `execute_batch`.
    pub sql: &'static str,
}

/// The migrations of this build, in order.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial",
        sql: include_str!("../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "auth",
        sql: include_str!("../migrations/0002_auth.sql"),
    },
    Migration {
        version: 3,
        name: "accounts",
        sql: include_str!("../migrations/0003_accounts.sql"),
    },
    Migration {
        version: 4,
        name: "second_factor",
        sql: include_str!("../migrations/0004_second_factor.sql"),
    },
    Migration {
        version: 5,
        name: "second_factor_failures",
        sql: include_str!("../migrations/0005_second_factor_failures.sql"),
    },
    Migration {
        version: 6,
        name: "second_factor_hardening",
        sql: include_str!("../migrations/0006_second_factor_hardening.sql"),
    },
    Migration {
        version: 7,
        name: "second_factor_window",
        sql: include_str!("../migrations/0007_second_factor_window.sql"),
    },
    Migration {
        version: 8,
        name: "api_tokens",
        sql: include_str!("../migrations/0008_api_tokens.sql"),
    },
    Migration {
        version: 9,
        name: "token_provenance",
        sql: include_str!("../migrations/0009_token_provenance.sql"),
    },
    Migration {
        version: 10,
        name: "login_review",
        sql: include_str!("../migrations/0010_login_review.sql"),
    },
    Migration {
        version: 11,
        name: "secrets",
        sql: include_str!("../migrations/0011_secrets.sql"),
    },
    Migration {
        version: 12,
        name: "totp_encryption",
        sql: include_str!("../migrations/0012_totp_encryption.sql"),
    },
    Migration {
        version: 13,
        name: "passkeys",
        sql: include_str!("../migrations/0013_passkeys.sql"),
    },
    Migration {
        version: 14,
        name: "account_administration",
        sql: include_str!("../migrations/0014_account_administration.sql"),
    },
    Migration {
        version: 15,
        name: "audit_log_indexes",
        sql: include_str!("../migrations/0015_audit_log_by_age.sql"),
    },
    Migration {
        version: 16,
        name: "former_admins",
        sql: include_str!("../migrations/0016_former_admins.sql"),
    },
    Migration {
        version: 17,
        name: "invitation_creators",
        sql: include_str!("../migrations/0017_invitation_creators.sql"),
    },
    Migration {
        version: 18,
        name: "managed_resources",
        sql: include_str!("../migrations/0018_managed_resources.sql"),
    },
    Migration {
        version: 19,
        name: "sign_in_changes",
        sql: include_str!("../migrations/0019_sign_in_changes.sql"),
    },
    Migration {
        version: 20,
        name: "notice_retries",
        sql: include_str!("../migrations/0020_notice_retries.sql"),
    },
    Migration {
        version: 21,
        name: "provider_identities",
        sql: include_str!("../migrations/0021_provider_identities.sql"),
    },
    Migration {
        version: 22,
        name: "zones",
        sql: include_str!("../migrations/0022_zones.sql"),
    },
    Migration {
        version: 23,
        name: "identity_ids",
        sql: include_str!("../migrations/0023_identity_ids.sql"),
    },
    Migration {
        version: 24,
        name: "app_addresses",
        sql: include_str!("../migrations/0024_app_addresses.sql"),
    },
    Migration {
        version: 25,
        name: "account_limits",
        sql: include_str!("../migrations/0025_account_limits.sql"),
    },
    Migration {
        version: 26,
        name: "name_holds",
        sql: include_str!("../migrations/0026_name_holds.sql"),
    },
    Migration {
        version: 27,
        name: "site_states",
        sql: include_str!("../migrations/0027_site_states.sql"),
    },
    Migration {
        version: 28,
        name: "publish_actor",
        sql: include_str!("../migrations/0028_publish_actor.sql"),
    },
    Migration {
        version: 29,
        name: "account_storage_limits",
        sql: include_str!("../migrations/0029_account_storage_limits.sql"),
    },
    Migration {
        version: 30,
        name: "site_passwords",
        sql: include_str!("../migrations/0030_site_passwords.sql"),
    },
    Migration {
        version: 31,
        name: "site_texts",
        sql: include_str!("../migrations/0031_site_texts.sql"),
    },
    Migration {
        version: 32,
        name: "text_pictures",
        sql: include_str!("../migrations/0032_text_pictures.sql"),
    },
    Migration {
        version: 33,
        name: "edit_links",
        sql: include_str!("../migrations/0033_edit_links.sql"),
    },
    Migration {
        version: 34,
        name: "session_list",
        sql: include_str!("../migrations/0034_session_list.sql"),
    },
    Migration {
        version: 35,
        name: "texts_read_once",
        sql: include_str!("../migrations/0035_texts_read_once.sql"),
    },
    Migration {
        version: 36,
        name: "hosting_periods",
        sql: include_str!("../migrations/0036_hosting_periods.sql"),
    },
    Migration {
        version: 37,
        name: "factor_times",
        sql: include_str!("../migrations/0037_factor_times.sql"),
    },
    Migration {
        version: 38,
        name: "provider_only",
        sql: include_str!("../migrations/0038_provider_only.sql"),
    },
    Migration {
        version: 39,
        name: "site_reports",
        sql: include_str!("../migrations/0039_site_reports.sql"),
    },
    Migration {
        version: 40,
        name: "site_keys",
        sql: include_str!("../migrations/0040_site_keys.sql"),
    },
    Migration {
        version: 41,
        name: "moderation",
        sql: include_str!("../migrations/0041_moderation.sql"),
    },
];

/// What [`migrate`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// Versions applied by this run, in order.
    pub applied: Vec<u32>,
    /// Schema version after the run.
    pub version: u32,
}

/// Hex SHA-256 of a migration's SQL.
#[must_use]
pub fn checksum(sql: &str) -> String {
    hex(&Sha256::digest(sql.as_bytes()))
}

/// Lowercase hex of some bytes.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        for nibble in [byte >> 4, byte & 0x0f] {
            out.push(char::from(
                *DIGITS.get(usize::from(nibble)).unwrap_or(&b'0'),
            ));
        }
    }
    out
}

/// Checks that the list is numbered 1, 2, 3, … without gaps or repeats.
fn check_list(migrations: &[Migration]) -> Result<(), DbError> {
    for (expected, migration) in (1_u32..).zip(migrations) {
        if migration.version != expected {
            return Err(DbError::InvalidMigrationList {
                position: expected,
                found: migration.version,
            });
        }
    }
    Ok(())
}

/// The highest applied version (0 for a new database).
///
/// # Errors
///
/// [`DbError::Sqlite`] when the table cannot be read.
pub fn current_version(conn: &Connection) -> Result<u32, DbError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'schema_migrations')",
        [],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(0);
    }
    let version: Option<u32> =
        conn.query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })?;
    Ok(version.unwrap_or(0))
}

/// Brings the schema up to the last of `migrations`.
///
/// # Errors
///
/// [`DbError::InvalidMigrationList`], [`DbError::ChecksumMismatch`],
/// [`DbError::SchemaTooNew`], [`DbError::MigrationFailed`] or [`DbError::Sqlite`].
pub fn migrate(
    conn: &mut Connection,
    migrations: &[Migration],
) -> Result<MigrationReport, DbError> {
    check_list(migrations)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
             version     INTEGER PRIMARY KEY,
             name        TEXT    NOT NULL,
             checksum    TEXT    NOT NULL,
             applied_at  INTEGER NOT NULL
         ) STRICT;",
    )?;
    let known = u32::try_from(migrations.len()).unwrap_or(u32::MAX);
    let applied: Vec<(u32, String)> = {
        let mut statement =
            conn.prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for (version, recorded) in &applied {
        let Some(migration) = migrations.iter().find(|m| m.version == *version) else {
            return Err(DbError::SchemaTooNew {
                found: *version,
                known,
            });
        };
        if checksum(migration.sql) != *recorded {
            return Err(DbError::ChecksumMismatch { version: *version });
        }
    }
    let mut report = MigrationReport {
        applied: Vec::new(),
        version: current_version(conn)?,
    };
    let start = report.version;
    for migration in migrations.iter().filter(|m| m.version > start) {
        let tx = conn.transaction()?;
        tx.execute_batch(migration.sql)
            .map_err(|source| DbError::MigrationFailed {
                version: migration.version,
                name: migration.name,
                source,
            })?;
        let _rows = tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at)
             VALUES (?1, ?2, ?3, unixepoch('subsec') * 1000)",
            params![migration.version, migration.name, checksum(migration.sql)],
        )?;
        tx.commit()?;
        report.applied.push(migration.version);
        report.version = migration.version;
    }
    Ok(report)
}

/// The recorded checksum of one applied version, if any (for tests and diagnostics).
///
/// # Errors
///
/// [`DbError::Sqlite`] when the table cannot be read.
pub fn recorded_checksum(conn: &Connection, version: u32) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row(
            "SELECT checksum FROM schema_migrations WHERE version = ?1",
            [version],
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Migration = Migration {
        version: 1,
        name: "first",
        sql: "CREATE TABLE a (x INTEGER) STRICT;",
    };
    const SECOND: Migration = Migration {
        version: 2,
        name: "second",
        sql: "CREATE TABLE b (y INTEGER) STRICT; INSERT INTO a VALUES (1);",
    };
    const BROKEN: Migration = Migration {
        version: 2,
        name: "broken",
        sql: "CREATE TABLE c (z INTEGER) STRICT; THIS IS NOT SQL;",
    };

    fn memory() -> Connection {
        Connection::open_in_memory().unwrap()
    }

    fn tables(conn: &Connection) -> Vec<String> {
        let mut statement = conn
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn hex_and_checksum() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
        assert_eq!(hex(&[]), "");
        assert_eq!(
            checksum(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn applies_everything_on_a_new_database() {
        let mut conn = memory();
        assert_eq!(current_version(&conn).unwrap(), 0);
        let report = migrate(&mut conn, &[FIRST, SECOND]).unwrap();
        assert_eq!(
            report,
            MigrationReport {
                applied: vec![1, 2],
                version: 2
            }
        );
        assert_eq!(tables(&conn), vec!["a", "b", "schema_migrations"]);
        assert_eq!(current_version(&conn).unwrap(), 2);
        assert_eq!(
            recorded_checksum(&conn, 2).unwrap(),
            Some(checksum(SECOND.sql))
        );
        assert_eq!(recorded_checksum(&conn, 3).unwrap(), None);
    }

    #[test]
    fn applies_only_pending_migrations_and_is_idempotent() {
        let mut conn = memory();
        assert_eq!(migrate(&mut conn, &[FIRST]).unwrap().applied, vec![1]);
        let report = migrate(&mut conn, &[FIRST, SECOND]).unwrap();
        assert_eq!(
            report,
            MigrationReport {
                applied: vec![2],
                version: 2
            }
        );
        let again = migrate(&mut conn, &[FIRST, SECOND]).unwrap();
        assert_eq!(
            again,
            MigrationReport {
                applied: vec![],
                version: 2
            }
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM a", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1, "migration 2 ran exactly once");
    }

    #[test]
    fn a_failing_migration_is_rolled_back() {
        let mut conn = memory();
        let error = migrate(&mut conn, &[FIRST, BROKEN]).unwrap_err();
        match &error {
            DbError::MigrationFailed { version, name, .. } => {
                assert_eq!((*version, *name), (2, "broken"));
            }
            other => panic!("{other:?}"),
        }
        assert!(
            error
                .to_string()
                .starts_with("migration 2 (broken) failed: ")
        );
        assert_eq!(current_version(&conn).unwrap(), 1);
        assert_eq!(tables(&conn), vec!["a", "schema_migrations"]);
    }

    #[test]
    fn refuses_an_edited_migration() {
        let mut conn = memory();
        let _ = migrate(&mut conn, &[FIRST]).unwrap();
        let edited = Migration {
            sql: "CREATE TABLE a (x INTEGER, extra TEXT) STRICT;",
            ..FIRST
        };
        let error = migrate(&mut conn, &[edited]).unwrap_err();
        assert!(matches!(error, DbError::ChecksumMismatch { version: 1 }));
        assert_eq!(
            error.to_string(),
            "migration 1 was changed after it was applied (checksum mismatch)"
        );
    }

    #[test]
    fn refuses_a_newer_schema() {
        let mut conn = memory();
        let _ = migrate(&mut conn, &[FIRST, SECOND]).unwrap();
        let error = migrate(&mut conn, &[FIRST]).unwrap_err();
        assert!(matches!(
            error,
            DbError::SchemaTooNew { found: 2, known: 1 }
        ));
        assert_eq!(
            error.to_string(),
            "the database has schema version 2, this build knows only up to 1 (downgrades are not supported)"
        );
    }

    #[test]
    fn refuses_a_list_with_gaps_or_repeats() {
        let mut conn = memory();
        for (list, position, found) in [
            (vec![SECOND], 1, 2),
            (vec![FIRST, FIRST], 2, 1),
            (
                vec![
                    FIRST,
                    Migration {
                        version: 3,
                        ..SECOND
                    },
                ],
                2,
                3,
            ),
        ] {
            let error = migrate(&mut conn, &list).unwrap_err();
            match error {
                DbError::InvalidMigrationList {
                    position: p,
                    found: f,
                } => assert_eq!((p, f), (position, found)),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(
            DbError::InvalidMigrationList {
                position: 2,
                found: 3
            }
            .to_string(),
            "migration list is not numbered 1, 2, 3, …: position 2 has version 3"
        );
        assert_eq!(tables(&conn), Vec::<String>::new(), "nothing was touched");
    }

    #[test]
    fn the_compiled_migrations_apply_cleanly() {
        let mut conn = memory();
        check_list(MIGRATIONS).unwrap();
        let report = migrate(&mut conn, MIGRATIONS).unwrap();
        assert_eq!(report.version, u32::try_from(MIGRATIONS.len()).unwrap());
        assert_eq!(
            tables(&conn),
            vec![
                "account_limits",
                "api_tokens",
                "app_addresses",
                "audit_log",
                "credentials",
                "edge_file",
                "factor_times",
                "hosting_periods",
                "instance_state",
                "invitations",
                "judged_sites",
                "oidc_identities",
                "passkeys",
                "password_resets",
                "plain_text_traces",
                "recovery_codes",
                "report_cases",
                "resources",
                "schema_migrations",
                "second_factor_challenges",
                "second_factor_failures",
                "secrets",
                "sessions",
                "sign_in_changes",
                "site_blocks",
                "site_drafts",
                "site_edit_links",
                "site_keys",
                "site_name_holds",
                "site_removals",
                "site_reports",
                "site_texts",
                "sites",
                "sqlite_sequence",
                "users",
                "zone_hosters",
                "zone_reserved_names",
                "zones"
            ]
        );
    }

    /// Migration 26 on a database that knows addresses of the app: each was seen 90 days before the end of its hold.
    /// A site from before was never published.
    #[test]
    fn the_name_holds_migration_derives_when_an_address_was_seen() {
        const DAY: i64 = 86_400_000;
        let mut conn = memory();
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..25]).unwrap().version, 25);
        conn.execute_batch(&format!(
            "INSERT INTO app_addresses (host, held_until, last_used) VALUES ('old.example.org', {}, 0);
             INSERT INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                public_sites, interstitial, managed, created_at, updated_at)
             VALUES (1, 'example.org', 1, 'user', 0, 0, 1, 1, 0, 1, 1);
             INSERT INTO sites (zone_id, name, chosen, visibility, created_at, updated_at)
             VALUES (1, 'garden', 0, 'internal', 1, 1);",
            100 * DAY
        ))
        .unwrap();
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..26]).unwrap().applied, [26]);
        let seen: i64 = conn
            .query_row("SELECT last_seen FROM app_addresses", [], |row| row.get(0))
            .unwrap();
        assert_eq!(seen, 10 * DAY);
        let site: (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT first_published_at, name_held_until FROM sites",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(site, (None, None));
    }

    /// Migration 27 on a database with sites, of an account and of nobody: nothing says that they were ever published,
    /// so they are drafts, which nobody is served and no clock deletes.
    #[test]
    fn the_site_states_migration_makes_every_site_a_draft() {
        let mut conn = memory();
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..26]).unwrap().version, 26);
        conn.execute_batch(
            "INSERT INTO users (id, login, kind, role, created_at, updated_at)
             VALUES (1, 'alice', 'person', 'user', 1, 1);
             INSERT INTO zones (id, dns_name, enabled, hosting_roles, accounts_only, anonymous_hosting,
                                public_sites, interstitial, managed, created_at, updated_at)
             VALUES (1, 'example.org', 1, 'user', 0, 1, 1, 1, 0, 1, 1);
             INSERT INTO sites (zone_id, name, chosen, owner_id, visibility, created_at, updated_at,
                                first_published_at)
             VALUES (1, 'garden', 1, 1, 'public', 1, 1, 5), (1, 'nobodys', 0, NULL, 'internal', 1, 1, NULL);",
        )
        .unwrap();
        assert_eq!(
            migrate(&mut conn, MIGRATIONS).unwrap().applied,
            [27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41]
        );
        let drafts: i64 = conn
            .query_row(
                "SELECT count(*) FROM sites WHERE state = 'draft' AND expires_at IS NULL
                 AND grace_from IS NULL AND bytes + files + folders = 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(drafts, 2);
    }

    /// Migration 9 on a database that already holds tokens (what an upgrade finds): the old
    /// tokens survive with no recorded provenance, the column is a real reference to a token
    /// (a missing parent is refused, a deleted parent takes its children with it) and nothing
    /// is left dangling.
    #[test]
    fn the_provenance_migration_upgrades_a_database_with_tokens() {
        let mut conn = memory();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        let known = &MIGRATIONS[..8];
        assert_eq!(migrate(&mut conn, known).unwrap().version, 8);
        let _ = conn
            .execute(
                "INSERT INTO users (login, kind, role, created_at, updated_at)
                 VALUES ('robot', 'service', 'admin', 1, 1)",
                [],
            )
            .unwrap();
        let _ = conn
            .execute(
                "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, created_at,
                                         updated_at)
                 VALUES (1, 'old', randomblob(32), 'sct_00000000', 'sites:read', 1, 1)",
                [],
            )
            .unwrap();
        let report = migrate(&mut conn, MIGRATIONS).unwrap();
        assert_eq!(
            report.applied,
            vec![
                9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29,
                30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41
            ]
        );
        let provenance: Option<i64> = conn
            .query_row(
                "SELECT issued_by_token_id FROM api_tokens WHERE name = 'old'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            provenance, None,
            "a token that existed before has no provenance"
        );
        let child = "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, created_at,
                                            updated_at, issued_by_token_id)
                     VALUES (1, ?1, randomblob(32), 'sct_00000000', 'sites:read', 2, 2, ?2)";
        // A parent that does not exist is refused.
        assert!(conn.execute(child, params!["orphan", 999]).is_err());
        // A parent that does, and a grandchild.
        let _ = conn.execute(child, params!["child", 1]).unwrap();
        let _ = conn.execute(child, params!["grandchild", 2]).unwrap();
        let violations: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(violations, 0);
        // Deleting a row any other way than through the store still takes its descendants.
        let _ = conn
            .execute("DELETE FROM api_tokens WHERE id = 1", [])
            .unwrap();
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM api_tokens", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        // The migration only added what the runner records.
        assert_eq!(
            recorded_checksum(&conn, 9).unwrap(),
            Some(checksum(MIGRATIONS[8].sql))
        );
    }

    /// Migration 10 on a database with open reset links (#307): a link with an issuing admin is
    /// `admin`, one without is `self` (the operator's and the owner's cannot be told apart, and
    /// `self` is the narrower), new rows must name a known origin.
    #[test]
    fn the_login_review_migration_gives_every_open_link_an_origin() {
        let mut conn = memory();
        let known = &MIGRATIONS[..9];
        assert_eq!(migrate(&mut conn, known).unwrap().version, 9);
        for login in ["admin", "alice", "bob"] {
            let _ = conn
                .execute(
                    "INSERT INTO users (login, kind, role, created_at, updated_at)
                     VALUES (?1, 'person', 'user', 1, 1)",
                    [login],
                )
                .unwrap();
        }
        let link = "INSERT INTO password_resets (token_hash, user_id, created_by, created_at,
                                                expires_at)
                    VALUES (randomblob(32), ?1, ?2, 1, 2)";
        let _ = conn.execute(link, params![2, 1]).unwrap();
        let _ = conn.execute(link, params![3, None::<i64>]).unwrap();
        let report = migrate(&mut conn, MIGRATIONS).unwrap();
        assert_eq!(
            report.applied,
            vec![
                10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30,
                31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41
            ]
        );
        let origins: Vec<(i64, String)> = {
            let mut statement = conn
                .prepare("SELECT user_id, origin FROM password_resets ORDER BY user_id")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(origins, [(2, "admin".to_owned()), (3, "self".to_owned())]);
        // A row that names no origin is the narrowest; an unknown name is refused.
        let _ = conn
            .execute(
                "INSERT INTO password_resets (token_hash, user_id, created_at, expires_at)
                 VALUES (randomblob(32), 1, 1, 2)",
                [],
            )
            .unwrap();
        let fresh: String = conn
            .query_row(
                "SELECT origin FROM password_resets WHERE user_id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(fresh, "self");
        assert!(
            conn.execute("UPDATE password_resets SET origin = 'cli'", [])
                .is_err()
        );
        assert_eq!(
            recorded_checksum(&conn, 10).unwrap(),
            Some(checksum(MIGRATIONS[9].sql))
        );
    }

    /// Migration 16 (#388): who was an admin and is none now is marked, with the time of the last
    /// demotion; nobody else is.
    #[test]
    fn the_former_admin_migration_reads_the_audit_log() {
        let mut conn = memory();
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..15]).unwrap().version, 15);
        for (login, kind, role) in [
            ("demoted", "person", "user"),
            ("twice", "person", "moderator"),
            ("back", "person", "admin"),
            ("never", "person", "user"),
            ("robot", "service", "user"),
        ] {
            let _ = conn
                .execute(
                    "INSERT INTO users (login, kind, role, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 1, 1)",
                    [login, kind, role],
                )
                .unwrap();
        }
        for (at, key, action, before) in [
            (10, "1", "user.role_changed", "admin"),
            (20, "2", "user.role_changed", "admin"),
            (30, "2", "user.role_changed", "admin"),
            (40, "2", "user.role_changed", "user"),
            (50, "3", "user.role_changed", "admin"),
            (60, "4", "user.role_changed", "moderator"),
            (70, "4", "user.disabled", "admin"),
            (80, "5", "user.role_changed", "admin"),
        ] {
            let _ = conn
                .execute(
                    "INSERT INTO audit_log (at, action, kind, key, before)
                     VALUES (?1, ?2, 'user', ?3, ?4)",
                    params![at, action, key, before],
                )
                .unwrap();
        }
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..16]).unwrap().version, 16);
        let marks: Vec<Option<i64>> = conn
            .prepare("SELECT admin_until FROM users ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(marks, [Some(10), Some(30), None, None, None]);
    }

    /// Migration 23 (#448) on a database with links: each keeps its number and values, still goes with its
    /// account and is one of a kind; and no number comes back, of a link that is there or of one that is gone.
    #[test]
    fn the_identity_migration_keeps_the_links_and_gives_no_number_again() {
        type Link = (i64, i64, String, String, i64, Option<i64>);
        let links = |conn: &Connection| -> Vec<Link> {
            conn.prepare(
                "SELECT id, user_id, issuer, subject, created_at, last_login_at
                 FROM oidc_identities ORDER BY id",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        };
        let link = "INSERT INTO oidc_identities (user_id, issuer, subject, created_at)
                    VALUES (?1, ?2, ?3, 5)";
        for (audited, next) in [
            // Only refused links and other kinds of rows: the largest number there is counts.
            (
                vec![
                    ("identity", "link:provider_taken"),
                    ("identity", ""),
                    ("user", "90"),
                ],
                8,
            ),
            (vec![("identity", "6")], 8),
            // A link that was removed, whose number was larger.
            (
                vec![("identity", "9"), ("identity", "12"), ("identity", "3")],
                13,
            ),
        ] {
            let mut conn = memory();
            conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
            assert_eq!(migrate(&mut conn, &MIGRATIONS[..22]).unwrap().version, 22);
            conn.execute_batch(
                "INSERT INTO users (login, kind, role, created_at, updated_at) VALUES
                     ('alice', 'person', 'user', 1, 1), ('bob', 'person', 'user', 1, 1),
                     ('carol', 'person', 'user', 1, 1);
                 INSERT INTO oidc_identities (id, user_id, issuer, subject, created_at, last_login_at)
                 VALUES (3, 2, 'https://id.example.com', 'b', 10, 20),
                        (7, 1, 'https://id.example.com', 'a', 11, NULL);",
            )
            .unwrap();
            for (kind, key) in audited {
                let _ = conn
                    .execute(
                        "INSERT INTO audit_log (at, action, kind, key) VALUES (1, 'x', ?1, ?2)",
                        [kind, key],
                    )
                    .unwrap();
            }
            let before = links(&conn);
            assert_eq!(before.len(), 2);
            assert_eq!(
                migrate(&mut conn, &MIGRATIONS[..23]).unwrap().applied,
                vec![23]
            );
            assert_eq!(links(&conn), before);
            // The rules of the table are still there.
            for (user, issuer, subject) in [
                (3, "https://id.example.com", "a"),
                (1, "https://id.example.com", "c"),
                (99, "https://id.example.com", "d"),
            ] {
                assert!(conn.execute(link, params![user, issuer, subject]).is_err());
            }
            let _ = conn.execute("DELETE FROM users WHERE id = 1", []).unwrap();
            assert_eq!(links(&conn), before[..1]);
            // The last link is gone, and the next one has a number of its own.
            let new = params![3, "https://id.example.com", "a"];
            let _ = conn.execute(link, new).unwrap();
            assert_eq!(conn.last_insert_rowid(), next);
        }
    }

    /// Migration 34 on a database with sessions: each gets a name of its own, and how it began is not known.
    #[test]
    fn the_migration_of_the_session_list_names_every_session() {
        let mut conn = memory();
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..33]).unwrap().version, 33);
        conn.execute_batch(
            "INSERT INTO users (login, kind, role, created_at, updated_at)
                 VALUES ('alice', 'person', 'user', 1, 1);
             INSERT INTO sessions (token_hash, csrf_hash, user_id, created_at, last_seen_at)
                 VALUES (randomblob(32), randomblob(32), 1, 1, 1),
                        (randomblob(32), randomblob(32), 1, 2, 2);",
        )
        .unwrap();
        assert_eq!(migrate(&mut conn, &MIGRATIONS[..34]).unwrap().applied, [34]);
        let (names, long, ways): (i64, i64, i64) = conn
            .query_row(
                "SELECT count(DISTINCT public_id), sum(length(public_id)), count(signed_in_with)
                 FROM sessions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!((names, long, ways), (2, 64, 0));
        for wrong in [
            "public_id = 'abc'",
            "public_id = '0000000000000000000000000000000G'",
            "public_id = (SELECT public_id FROM sessions WHERE id = 2)",
            "signed_in_with = 'magic'",
        ] {
            let update = format!("UPDATE sessions SET {wrong} WHERE id = 1");
            assert!(conn.execute(&update, []).is_err(), "{wrong}");
        }
    }

    /// Without a link so far, the first one is number 1, and its number does not come back.
    #[test]
    fn the_first_link_after_the_identity_migration_is_number_one() {
        let mut conn = memory();
        let _report = migrate(&mut conn, MIGRATIONS).unwrap();
        conn.execute_batch(
            "INSERT INTO users (login, kind, role, created_at, updated_at)
             VALUES ('alice', 'person', 'user', 1, 1);",
        )
        .unwrap();
        for number in [1, 2] {
            let _ = conn
                .execute(
                    "INSERT INTO oidc_identities (user_id, issuer, subject, created_at)
                     VALUES (1, 'https://id.example.com', 'a', 5)",
                    [],
                )
                .unwrap();
            assert_eq!(conn.last_insert_rowid(), number);
            let _ = conn.execute("DELETE FROM oidc_identities", []).unwrap();
        }
    }

    /// What the file of `edge` was made from is known after the update, so no text counts as read because of it.
    #[test]
    fn the_migration_to_texts_read_once_knows_the_file_of_edge() {
        let mut conn = memory();
        let _report = migrate(&mut conn, &MIGRATIONS[..34]).unwrap();
        conn.execute_batch("UPDATE edge_file SET last = zeroblob(16), next = randomblob(16)")
            .unwrap();
        let _report = migrate(&mut conn, MIGRATIONS).unwrap();
        let same: bool = conn
            .query_row(
                "SELECT written = last AND writing = next AND deleted = 0 FROM edge_file",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(same);
    }
}
