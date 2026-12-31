//! Bootstrap without clicks (SPEC 10.7, ADR 0010 decision 8).
//!
//! On the first start with an empty database the app applies an optional configuration
//! file (`STUFFCLOUD_BOOTSTRAP_CONFIG`) once, in one transaction, and records that the
//! bootstrap ran. Every later start ignores the bootstrap inputs with a log line; later
//! changes go through the API. The file is never read again after the first start, so it
//! can be removed.
//!
//! The file is JSON in the shape of the declarative configuration (SPEC 10.6):
//!
//! ```json
//! { "version": 1, "settings": { "reserved-names": { "names": ["intranet", "wiki"] } } }
//! ```
//!
//! Only the resources that exist so far are accepted (the settings groups `reserved-names`,
//! `signup`, `second-factor`, `smtp`, `oidc`, `provider-only`, `appearance`, `legal`, `tokens`, `quotas`, `lifetimes`, `texts`, `archives`, `anonymous-sites`, `blocklist` and `tools`); every problem in the file is reported at once with a JSON Pointer, and
//! the app refuses to start. The file never holds secrets (ADR 0010 decision 4). YAML
//! arrives with the CLI's `validate`/`plan`/`apply` (H-13, #57), which shares this format.
//! The first admin (`STUFFCLOUD_BOOTSTRAP_ADMIN_*`, the local break-glass admin) is created in
//! the same transaction, and so is the bootstrap token (`STUFFCLOUD_BOOTSTRAP_TOKEN_FILE`, A-08):
//! a service account with the role `admin` and a token whose secret the operator supplied
//! (stored as its hash). The token is checked like any other (an admin scope expires within the
//! maximum of the `tokens` group, which the same file may set); a refusal stops the first start, and
//! so does a file that is missing or holds no usable secret. After the first start the file is not
//! needed any more, so a missing one is fine, because the secret of a live admin token does not have
//! to stay on the disk (#300), and one that is emptied or cannot be read only gets a warning (#337).

use std::fmt;
use std::path::Path;

use serde_json::Value;
use stuffcloud_core::anonymous_sites::AnonymousSites;
use stuffcloud_core::api_token::{DAY_MS, GrantLimits, Issuer, check_grant};
use stuffcloud_core::archive_settings::ArchiveSettings;
use stuffcloud_core::blocklist_limits::BlocklistLimits;
use stuffcloud_core::body::{Writable, canonical, parse_writable_value};
use stuffcloud_core::field::{FieldError, FieldErrorCode, JsonPointer};
use stuffcloud_core::legal::Legal;
use stuffcloud_core::lifetime::Lifetimes;
use stuffcloud_core::oidc::Oidc;
use stuffcloud_core::provider_only::ProviderOnly;
use stuffcloud_core::required_factor::RequiredFactor;
use stuffcloud_core::scope::Permission;
use stuffcloud_core::secret::{stored_in, values_in};
use stuffcloud_core::session::Role;
use stuffcloud_core::settings::{Appearance, Quotas, ReservedNames, Signup, TokenLimits};
use stuffcloud_core::smtp::Smtp;
use stuffcloud_core::text_settings::TextSettings;
use stuffcloud_core::tool_switches::ToolSwitches;
use stuffcloud_db::{BootstrapOutcome, Change, Database, DbError, NewAccount, TokenFields};

use crate::config::{BOOTSTRAP_TOKEN_NAME, BootstrapToken, TokenFileProblem};
use crate::settings::KIND;
use crate::tokens::issued;

/// The only file format version so far.
pub const FILE_VERSION: u64 = 1;

/// One resource the bootstrap writes: kind, key, canonical body.
pub type BootstrapWrite = (&'static str, &'static str, String);

/// Why the bootstrap failed.
#[derive(Debug)]
pub enum BootstrapError {
    /// The file could not be read.
    Read {
        /// The file.
        path: String,
        /// What went wrong.
        error: std::io::Error,
    },
    /// The file is not JSON.
    Malformed(String),
    /// The file has invalid entries (all of them).
    Invalid(Vec<FieldError>),
    /// The file with the secret of the bootstrap token gives none.
    TokenFile(TokenFileProblem),
    /// The bootstrap token breaks a rule of tokens.
    Token(String),
    /// The database failed.
    Database(DbError),
}

impl fmt::Display for BootstrapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, error } => {
                write!(
                    f,
                    "cannot read the bootstrap configuration {path:?}: {}",
                    error.kind()
                )
            }
            Self::Malformed(message) => {
                write!(
                    f,
                    "the bootstrap configuration is not valid JSON: {message}"
                )
            }
            Self::Invalid(errors) => {
                f.write_str("the bootstrap configuration is invalid:")?;
                for error in errors {
                    write!(f, "\n  {error}")?;
                }
                Ok(())
            }
            Self::TokenFile(problem) => write!(
                f,
                "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE: {problem} (the first start needs the secret)"
            ),
            Self::Token(reason) => write!(f, "the bootstrap token is refused: {reason}"),
            Self::Database(error) => write!(f, "bootstrap failed: {error}"),
        }
    }
}

impl std::error::Error for BootstrapError {}

/// What the bootstrap did on this start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootstrapReport {
    /// First start: these changes were applied (empty without a file).
    Applied(Vec<Change>),
    /// A later start: the inputs were ignored; the bootstrap ran at this time.
    Ignored {
        /// Unix milliseconds of the first start.
        bootstrapped_at: i64,
    },
    /// The database already held data without a bootstrap record; nothing was applied.
    SkippedNotEmpty,
}

fn parse_resource<T: Writable>(value: Value, at: &JsonPointer) -> Result<String, Vec<FieldError>> {
    parse_writable_value::<T>(value)
        .and_then(|document| {
            // The file never holds a secret value, and on the first start nothing is stored yet.
            let mut errors = values_in(&document);
            errors.extend(stored_in(&document));
            if errors.is_empty() {
                Ok(canonical(&document))
            } else {
                Err(errors)
            }
        })
        .map_err(|errors| {
            errors
                .into_iter()
                .map(|error| error.nested_in(at))
                .collect()
        })
}

fn expect_object(
    value: Value,
    at: &JsonPointer,
    errors: &mut Vec<FieldError>,
) -> Option<serde_json::Map<String, Value>> {
    if let Value::Object(map) = value {
        Some(map)
    } else {
        errors.push(FieldError::new(
            at.clone(),
            FieldErrorCode::InvalidType,
            "expected a JSON object",
        ));
        None
    }
}

/// The settings group `group` of the file, checked; `None` when there is none of that name.
fn parse_group(
    group: &str,
    document: Value,
    at: &JsonPointer,
) -> Option<(&'static str, Result<String, Vec<FieldError>>)> {
    if group == ReservedNames::GROUP {
        Some((
            ReservedNames::GROUP,
            parse_resource::<ReservedNames>(document, at),
        ))
    } else if group == RequiredFactor::GROUP {
        Some((
            RequiredFactor::GROUP,
            parse_resource::<RequiredFactor>(document, at),
        ))
    } else if group == ProviderOnly::GROUP {
        Some((
            ProviderOnly::GROUP,
            parse_resource::<ProviderOnly>(document, at),
        ))
    } else if group == Signup::GROUP {
        Some((Signup::GROUP, parse_resource::<Signup>(document, at)))
    } else if group == Smtp::GROUP {
        Some((Smtp::GROUP, parse_resource::<Smtp>(document, at)))
    } else if group == Oidc::GROUP {
        Some((Oidc::GROUP, parse_resource::<Oidc>(document, at)))
    } else if group == Appearance::GROUP {
        Some((
            Appearance::GROUP,
            parse_resource::<Appearance>(document, at),
        ))
    } else if group == TokenLimits::GROUP {
        Some((
            TokenLimits::GROUP,
            parse_resource::<TokenLimits>(document, at),
        ))
    } else if group == Lifetimes::GROUP {
        Some((Lifetimes::GROUP, parse_resource::<Lifetimes>(document, at)))
    } else if group == TextSettings::GROUP {
        Some((
            TextSettings::GROUP,
            parse_resource::<TextSettings>(document, at),
        ))
    } else if group == ArchiveSettings::GROUP {
        Some((
            ArchiveSettings::GROUP,
            parse_resource::<ArchiveSettings>(document, at),
        ))
    } else if group == AnonymousSites::GROUP {
        Some((
            AnonymousSites::GROUP,
            parse_resource::<AnonymousSites>(document, at),
        ))
    } else if group == BlocklistLimits::GROUP {
        Some((
            BlocklistLimits::GROUP,
            parse_resource::<BlocklistLimits>(document, at),
        ))
    } else if group == Quotas::GROUP {
        Some((Quotas::GROUP, parse_resource::<Quotas>(document, at)))
    } else if group == ToolSwitches::GROUP {
        Some((
            ToolSwitches::GROUP,
            parse_resource::<ToolSwitches>(document, at),
        ))
    } else if group == Legal::GROUP {
        Some((Legal::GROUP, parse_resource::<Legal>(document, at)))
    } else {
        None
    }
}

/// Parses a bootstrap file into the writes it asks for, reporting every problem.
///
/// # Errors
///
/// [`BootstrapError::Malformed`] or [`BootstrapError::Invalid`].
pub fn parse_file(bytes: &[u8]) -> Result<Vec<BootstrapWrite>, BootstrapError> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|error| BootstrapError::Malformed(error.to_string()))?;
    let root = JsonPointer::root();
    let mut errors = Vec::new();
    let mut writes = Vec::new();
    let Some(top) = expect_object(value, &root, &mut errors) else {
        return Err(BootstrapError::Invalid(errors));
    };
    if top.get("version").and_then(Value::as_u64) != Some(FILE_VERSION) {
        errors.push(FieldError::new(
            root.key("version"),
            FieldErrorCode::InvalidValue,
            format!("version must be {FILE_VERSION}"),
        ));
    }
    for (name, value) in top {
        match name.as_str() {
            "version" => {}
            "settings" => {
                let at = root.key("settings");
                let Some(groups) = expect_object(value, &at, &mut errors) else {
                    continue;
                };
                for (group, document) in groups {
                    let group_at = at.key(&group);
                    if let Some((name, result)) = parse_group(&group, document, &group_at) {
                        match result {
                            Ok(body) => writes.push((KIND, name, body)),
                            Err(found) => errors.extend(found),
                        }
                    } else {
                        errors.push(FieldError::new(
                            group_at,
                            FieldErrorCode::UnknownField,
                            format!("unknown settings group {group:?}"),
                        ));
                    }
                }
            }
            _ => errors.push(FieldError::new(
                root.key(&name),
                FieldErrorCode::UnknownField,
                format!("unknown section {name:?}"),
            )),
        }
    }
    if errors.is_empty() {
        Ok(writes)
    } else {
        Err(BootstrapError::Invalid(errors))
    }
}

/// The limits of tokens on the first start: the `tokens` group of the file, or the defaults.
fn limits_of(writes: &[BootstrapWrite]) -> TokenLimits {
    writes
        .iter()
        .find(|(kind, key, _body)| *kind == KIND && *key == TokenLimits::GROUP)
        .and_then(|(_kind, _key, body)| serde_json::from_str(body).ok())
        .unwrap_or_default()
}

/// What the database stores of the bootstrap token, after the rules of tokens.
///
/// # Errors
///
/// [`BootstrapError::Token`] with every broken rule.
pub fn token_fields(
    token: &BootstrapToken,
    writes: &[BootstrapWrite],
    now: i64,
) -> Result<TokenFields, BootstrapError> {
    let limits = limits_of(writes);
    let expires_at = now.saturating_add(i64::from(token.days).saturating_mul(DAY_MS));
    let scopes: Vec<Permission> = token.scopes.iter().collect();
    check_grant(
        &Issuer::Operator,
        Role::Admin,
        &scopes,
        Some(expires_at),
        GrantLimits {
            now,
            admin_max_ms: limits.admin_max_ms(),
        },
    )
    .map_err(|refusal| BootstrapError::Token(refusal.to_string()))?;
    Ok(TokenFields {
        scopes: token.scopes.clone(),
        expires_at: Some(expires_at),
        issued_by: None,
    })
}

/// Runs the bootstrap on startup (synchronously, before the server starts).
///
/// # Errors
///
/// See [`BootstrapError`]; the app then refuses to start.
pub fn run(
    db: &Database,
    file: Option<&Path>,
    admin: Option<&NewAccount<'_>>,
    now: i64,
) -> Result<BootstrapReport, BootstrapError> {
    run_with(db, file, admin, None, None, now)
}

/// Whether the deployment still names a bootstrap token: its file was read, or is of no use.
const fn names_a_token(token: Option<&BootstrapToken>, problem: Option<&TokenFileProblem>) -> bool {
    token.is_some() || problem.is_some()
}

/// What a later start warns about: a file that is there and gives no secret. A missing one is as it
/// should be.
fn worth_a_warning(problem: Option<&TokenFileProblem>) -> Option<&str> {
    match problem {
        Some(TokenFileProblem::Unusable(reason)) => Some(reason),
        Some(TokenFileProblem::Missing) | None => None,
    }
}

/// [`run`], and also the bootstrap token. `token_problem`: why the file named for its secret gives
/// none ([`crate::config::Config::bootstrap_token_problem`]); only the first start fails for it.
///
/// # Errors
///
/// See [`BootstrapError`]; the app then refuses to start.
pub fn run_with(
    db: &Database,
    file: Option<&Path>,
    admin: Option<&NewAccount<'_>>,
    token: Option<&BootstrapToken>,
    token_problem: Option<&TokenFileProblem>,
    now: i64,
) -> Result<BootstrapReport, BootstrapError> {
    if let Some(at) = db.bootstrapped_at().map_err(BootstrapError::Database)? {
        if let Some(problem) = worth_a_warning(token_problem) {
            tracing::warn!(
                target: "stuffcloud::bootstrap",
                problem,
                "the file of STUFFCLOUD_BOOTSTRAP_TOKEN_FILE gives no secret; the first start used it and nothing needs it now"
            );
        }
        if names_a_token(token, token_problem) {
            tracing::info!(
                target: "stuffcloud::bootstrap",
                bootstrapped_at = at,
                "the instance is already bootstrapped; STUFFCLOUD_BOOTSTRAP_TOKEN_FILE is ignored (the bootstrap token was created on the first start): remove the variable and the file from the deployment"
            );
        }
        if admin.is_some() {
            tracing::info!(
                target: "stuffcloud::bootstrap",
                bootstrapped_at = at,
                "the instance is already bootstrapped; STUFFCLOUD_BOOTSTRAP_ADMIN_* is ignored (the first admin exists): remove the variables (and the password file) from the deployment"
            );
        }
        if file.is_some() {
            tracing::info!(
                target: "stuffcloud::bootstrap",
                bootstrapped_at = at,
                "the instance is already bootstrapped; STUFFCLOUD_BOOTSTRAP_CONFIG is ignored (change the configuration through the API)"
            );
        }
        return Ok(BootstrapReport::Ignored {
            bootstrapped_at: at,
        });
    }
    if let Some(problem) = token_problem {
        return Err(BootstrapError::TokenFile(problem.clone()));
    }
    let writes = match file {
        Some(path) => {
            let bytes = std::fs::read(path).map_err(|error| BootstrapError::Read {
                path: path.display().to_string(),
                error,
            })?;
            parse_file(&bytes)?
        }
        None => Vec::new(),
    };
    let prepared = token
        .map(|token| {
            token_fields(token, &writes, now).map(|fields| (token, fields, issued(&token.secret)))
        })
        .transpose()?;
    let stored = prepared
        .as_ref()
        .map(|(token, fields, secret)| stuffcloud_db::BootstrapToken {
            login: &token.login,
            name: BOOTSTRAP_TOKEN_NAME,
            fields,
            secret,
        });
    let outcome = db
        .bootstrap_with(
            &writes
                .iter()
                .map(|(kind, key, body)| (*kind, *key, body.clone()))
                .collect::<Vec<_>>(),
            admin,
            stored.as_ref(),
            now,
        )
        .map_err(BootstrapError::Database)?;
    Ok(match outcome {
        BootstrapOutcome::Applied { changes } => {
            tracing::info!(
                target: "stuffcloud::bootstrap",
                resources = changes.len(),
                "first start: bootstrap applied"
            );
            BootstrapReport::Applied(changes)
        }
        BootstrapOutcome::AlreadyDone { at } => BootstrapReport::Ignored {
            bootstrapped_at: at,
        },
        BootstrapOutcome::NotEmpty => {
            tracing::warn!(
                target: "stuffcloud::bootstrap",
                "the database already holds data; the bootstrap was skipped"
            );
            BootstrapReport::SkippedNotEmpty
        }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn invalid(file: &Value) -> Vec<(String, FieldErrorCode)> {
        match parse_file(file.to_string().as_bytes()) {
            Err(BootstrapError::Invalid(errors)) => errors
                .into_iter()
                .map(|error| (error.pointer.as_str().to_owned(), error.code))
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_a_valid_file() {
        let writes = parse_file(
            json!({"version": 1, "settings": {"reserved-names": {"names": ["intranet"], "meta": {}}}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(
            writes,
            vec![(
                KIND,
                "reserved-names",
                "{\"names\":[\"intranet\"]}".to_owned()
            )]
        );
        assert_eq!(parse_file(br#"{"version":1}"#).unwrap(), Vec::new());
        assert_eq!(
            parse_file(br#"{"version":1,"settings":{}}"#).unwrap(),
            Vec::new()
        );
    }

    #[test]
    fn reports_every_problem_with_a_pointer() {
        assert_eq!(
            invalid(&json!({
                "version": 2,
                "zones": [],
                "settings": {"reserved-names": {"names": ["ok1", "BAD"], "x": 1}, "nope": {}}
            })),
            vec![
                ("/version".to_owned(), FieldErrorCode::InvalidValue),
                ("/settings/nope".to_owned(), FieldErrorCode::UnknownField),
                (
                    "/settings/reserved-names/x".to_owned(),
                    FieldErrorCode::UnknownField
                ),
                (
                    "/settings/reserved-names/names/1".to_owned(),
                    FieldErrorCode::InvalidValue
                ),
                ("/zones".to_owned(), FieldErrorCode::UnknownField),
            ]
        );
        assert_eq!(
            invalid(&json!({})),
            vec![("/version".to_owned(), FieldErrorCode::InvalidValue)]
        );
        assert_eq!(
            invalid(&json!({"version": "1"})),
            vec![("/version".to_owned(), FieldErrorCode::InvalidValue)]
        );
    }

    #[test]
    fn takes_the_smtp_group_with_a_reference_and_reports_what_is_wrong_with_it() {
        let smtp = json!({
            "host": "mailpit", "port": 1025, "security": "none", "username": null,
            "password": null, "from": "noreply@stuff.localhost", "from_name": null
        });
        let writes = parse_file(
            json!({"version": 1, "settings": {"smtp": smtp}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(writes.len(), 1);
        assert_eq!((writes[0].0, writes[0].1), (KIND, "smtp"));
        assert_eq!(
            writes[0].2,
            r#"{"host":"mailpit","port":1025,"security":"none","username":null,"password":null,"from":"noreply@stuff.localhost","from_name":null}"#
        );
        let with_reference = json!({
            "host": "smtp.example.com", "port": 587, "security": "starttls", "username": "u",
            "password": {"ref": "STUFFCLOUD_SECRET_SMTP"}, "from": "noreply@example.com",
            "from_name": "stuffcloud"
        });
        assert!(
            parse_file(
                json!({"version": 1, "settings": {"smtp": with_reference}})
                    .to_string()
                    .as_bytes()
            )
            .is_ok()
        );
        // A secret value is no part of a configuration file: only a reference.
        // And there is no stored one yet.
        for (secret, member) in [
            (json!({"value": "hunter2"}), "value"),
            (json!({"stored": true}), "stored"),
        ] {
            let document = json!({
                "host": "smtp.example.com", "port": 587, "security": "starttls", "username": "u",
                "password": secret, "from": "noreply@example.com", "from_name": null
            });
            assert_eq!(
                invalid(&json!({"version": 1, "settings": {"smtp": document}})),
                vec![(
                    format!("/settings/smtp/password/{member}"),
                    FieldErrorCode::InvalidValue
                )]
            );
        }
        // Every missing member is reported at its place.
        let missing = invalid(&json!({"version": 1, "settings": {"smtp": {}}}));
        assert_eq!(missing.len(), 7);
        assert!(
            missing
                .iter()
                .all(|(pointer, code)| pointer.starts_with("/settings/smtp/")
                    && *code == FieldErrorCode::MissingField)
        );
    }

    #[test]
    fn refuses_wrong_types() {
        assert_eq!(
            invalid(&json!([])),
            vec![(String::new(), FieldErrorCode::InvalidType)]
        );
        assert_eq!(
            invalid(&json!({"version": 1, "settings": []})),
            vec![("/settings".to_owned(), FieldErrorCode::InvalidType)]
        );
        assert_eq!(
            invalid(&json!({"version": 1, "settings": {"reserved-names": 5}})),
            vec![(
                "/settings/reserved-names".to_owned(),
                FieldErrorCode::InvalidType
            )]
        );
        match parse_file(b"{") {
            Err(BootstrapError::Malformed(message)) => assert!(message.contains("EOF")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parse_resource_maps_body_errors() {
        let at = JsonPointer::root().key("x");
        let errors = parse_resource::<ReservedNames>(json!({"names": [1]}), &at).unwrap_err();
        assert_eq!(errors[0].pointer.as_str(), "/x/names/0");
        assert_eq!(errors[0].code, FieldErrorCode::InvalidType);
    }

    #[test]
    fn messages() {
        let read = BootstrapError::Read {
            path: "/etc/x.json".to_owned(),
            error: std::io::Error::from(std::io::ErrorKind::NotFound),
        };
        assert_eq!(
            read.to_string(),
            "cannot read the bootstrap configuration \"/etc/x.json\": entity not found"
        );
        assert_eq!(
            BootstrapError::Malformed("EOF".to_owned()).to_string(),
            "the bootstrap configuration is not valid JSON: EOF"
        );
        let invalid = BootstrapError::Invalid(vec![FieldError::new(
            JsonPointer::root().key("version"),
            FieldErrorCode::InvalidValue,
            "version must be 1",
        )]);
        assert_eq!(
            invalid.to_string(),
            "the bootstrap configuration is invalid:\n  /version: version must be 1"
        );
        assert_eq!(
            BootstrapError::Token("x".to_owned()).to_string(),
            "the bootstrap token is refused: x"
        );
        assert_eq!(
            BootstrapError::Database(DbError::Poisoned).to_string(),
            "bootstrap failed: the database connection is unusable after a panic"
        );
    }

    fn database() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("b.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        (dir, db)
    }

    #[test]
    fn runs_once_and_ignores_the_file_afterwards() {
        let (dir, db) = database();
        let file = dir.path().join("bootstrap.json");
        std::fs::write(
            &file,
            json!({"version": 1, "settings": {"reserved-names": {"names": ["intranet"]}}})
                .to_string(),
        )
        .unwrap();
        assert_eq!(
            run(&db, Some(&file), None, 1000).unwrap(),
            BootstrapReport::Applied(vec![Change::Created])
        );
        let stored = db.get(KIND, "reserved-names").unwrap().unwrap();
        assert_eq!(stored.body, "{\"names\":[\"intranet\"]}");

        // A later start: the file may even be gone or broken now.
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(
            run(&db, Some(&file), None, 2000).unwrap(),
            BootstrapReport::Ignored {
                bootstrapped_at: 1000
            }
        );
        assert_eq!(
            run(&db, None, None, 3000).unwrap(),
            BootstrapReport::Ignored {
                bootstrapped_at: 1000
            }
        );
        assert_eq!(db.get(KIND, "reserved-names").unwrap(), Some(stored));
    }

    #[test]
    fn first_start_without_a_file_still_counts() {
        let (dir, db) = database();
        assert_eq!(
            run(&db, None, None, 5).unwrap(),
            BootstrapReport::Applied(vec![])
        );
        let file = dir.path().join("late.json");
        std::fs::write(
            &file,
            r#"{"version":1,"settings":{"reserved-names":{"names":["intranet"]}}}"#,
        )
        .unwrap();
        assert_eq!(
            run(&db, Some(&file), None, 6).unwrap(),
            BootstrapReport::Ignored { bootstrapped_at: 5 }
        );
        assert_eq!(db.get(KIND, "reserved-names").unwrap(), None);
    }

    #[test]
    fn a_broken_or_missing_file_stops_the_first_start() {
        let (dir, db) = database();
        let missing = dir.path().join("missing.json");
        assert!(matches!(
            run(&db, Some(&missing), None, 1),
            Err(BootstrapError::Read { .. })
        ));
        let broken = dir.path().join("broken.json");
        std::fs::write(
            &broken,
            r#"{"version":1,"settings":{"reserved-names":{"names":["X"]}}}"#,
        )
        .unwrap();
        assert!(matches!(
            run(&db, Some(&broken), None, 1),
            Err(BootstrapError::Invalid(_))
        ));
        assert_eq!(db.bootstrapped_at().unwrap(), None, "nothing was recorded");
    }

    fn boot_token(days: u32, scopes: &[&str]) -> BootstrapToken {
        BootstrapToken {
            login: stuffcloud_core::account::Login::parse("automation").unwrap(),
            scopes: stuffcloud_core::scope::Scopes::parse(scopes.iter().copied()).unwrap(),
            days,
            secret: stuffcloud_core::api_token::secret_from([
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22,
                23, 24, 25, 26, 27, 28, 29, 30, 31,
            ]),
        }
    }

    #[test]
    fn the_bootstrap_token_is_created_once_with_its_hash() {
        const NOW: i64 = 1_000_000;
        let (_dir, db) = database();
        let token = boot_token(30, &["admin:settings:write", "sites:write"]);
        assert_eq!(
            run_with(&db, None, None, Some(&token), None, NOW).unwrap(),
            BootstrapReport::Applied(vec![])
        );
        let account = db.service_account(&token.login).unwrap().unwrap();
        assert_eq!(account.role, Role::Admin);
        let hash = stuffcloud_db::token_hash(token.secret.token());
        let stuffcloud_db::TokenLookup::Active(found) = db.find_token(&hash, NOW).unwrap() else {
            panic!("no bootstrap token")
        };
        assert_eq!(found.name, BOOTSTRAP_TOKEN_NAME);
        assert_eq!(found.owner.id, account.id);
        assert_eq!(found.scopes, token.scopes);
        assert_eq!(found.expires_at, Some(NOW + 30 * DAY_MS));
        assert_eq!(found.prefix, token.secret.visible_prefix());
        // A later start ignores it, also with another secret.
        let other = BootstrapToken {
            secret: stuffcloud_core::api_token::secret_from([9; 32]),
            ..token.clone()
        };
        assert_eq!(
            run_with(&db, None, None, Some(&other), None, NOW + 1).unwrap(),
            BootstrapReport::Ignored {
                bootstrapped_at: NOW
            }
        );
        let other_hash = stuffcloud_db::token_hash(other.secret.token());
        assert_eq!(
            db.find_token(&other_hash, NOW + 1).unwrap(),
            stuffcloud_db::TokenLookup::Unknown
        );
    }

    /// A later start points out the leftover variable whether or not its file is still there.
    #[test]
    fn a_token_file_is_named_when_it_was_read_or_is_of_no_use() {
        let token = boot_token(30, &["sites:write"]);
        let missing = TokenFileProblem::Missing;
        assert!(!names_a_token(None, None));
        assert!(names_a_token(Some(&token), None));
        assert!(names_a_token(None, Some(&missing)));
        assert!(names_a_token(Some(&token), Some(&missing)));
        // Only a file that is there and useless is worth a warning.
        assert_eq!(worth_a_warning(None), None);
        assert_eq!(worth_a_warning(Some(&missing)), None);
        let empty = TokenFileProblem::Unusable("the file is empty".to_owned());
        assert_eq!(worth_a_warning(Some(&empty)), Some("the file is empty"));
    }

    /// #300 for a missing file, #337 for one that was emptied or cannot be read any more.
    #[test]
    fn a_useless_token_file_stops_only_the_first_start() {
        for (problem, text) in [
            (
                TokenFileProblem::Missing,
                "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE: the file it names does not exist (the first start needs the secret)",
            ),
            (
                TokenFileProblem::Unusable("the file is empty".to_owned()),
                "STUFFCLOUD_BOOTSTRAP_TOKEN_FILE: the file is empty (the first start needs the secret)",
            ),
        ] {
            let (_dir, db) = database();
            let error = run_with(&db, None, None, None, Some(&problem), 5).unwrap_err();
            assert_eq!(error.to_string(), text);
            assert_eq!(db.bootstrapped_at().unwrap(), None, "nothing was recorded");
            let token = boot_token(30, &["sites:write"]);
            assert!(run_with(&db, None, None, Some(&token), None, 6).is_ok());
            assert_eq!(
                run_with(&db, None, None, None, Some(&problem), 7).unwrap(),
                BootstrapReport::Ignored { bootstrapped_at: 6 }
            );
        }
    }

    #[test]
    fn the_bootstrap_token_follows_the_rules_of_tokens() {
        const NOW: i64 = 5_000;
        let admin = boot_token(91, &["admin:users:write"]);
        let error = token_fields(&admin, &[], NOW).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the bootstrap token is refused: the token is invalid: /expires_at: a token with an admin scope (admin:users:write) may live at most 90 days (settings group tokens);"
        );
        // The file's `tokens` group raises the maximum for the same start.
        let longer = vec![(
            KIND,
            TokenLimits::GROUP,
            r#"{"admin_max_days":120}"#.to_owned(),
        )];
        assert_eq!(
            token_fields(&admin, &longer, NOW).unwrap(),
            TokenFields {
                scopes: admin.scopes.clone(),
                expires_at: Some(NOW + 91 * DAY_MS),
                issued_by: None,
            }
        );
        // Another group is not taken for it, and a broken body means the defaults.
        let other = vec![(KIND, Signup::GROUP, r#"{"admin_max_days":120}"#.to_owned())];
        assert!(token_fields(&admin, &other, NOW).is_err());
        let broken = vec![(KIND, TokenLimits::GROUP, "{".to_owned())];
        assert!(token_fields(&admin, &broken, NOW).is_err());
        // A token without an admin scope may live longer than the maximum.
        let plain = boot_token(365, &["sites:write"]);
        assert!(token_fields(&plain, &[], NOW).is_ok());
        // Nothing was written by a refused start.
        let (_dir, db) = database();
        assert!(matches!(
            run_with(&db, None, None, Some(&admin), None, NOW),
            Err(BootstrapError::Token(_))
        ));
        assert_eq!(db.bootstrapped_at().unwrap(), None);
        assert_eq!(db.service_account(&admin.login).unwrap(), None);
    }

    #[test]
    fn the_file_sets_the_groups_about_sites() {
        let writes = parse_file(
            br#"{"version":1,"settings":{
                "lifetimes":{"default_lifetime":"7d","max_days":90,"grace_days":3},
                "texts":{"max_files":5,"file_kilobytes":10,"text_kilobytes":20,"pictures":false},
                "archives":{"ratio":50,"at_once":4,"at_once_per_account":2},
                "anonymous-sites":{"site_megabytes":5,"site_files":50,"site_folders":20,"max_days":7,"sites":10,"storage_megabytes":40},
                "blocklist":{"hashes":5,"paths":6,"texts":7},
                "quotas":{"sites_per_account":5,"site_megabytes":6,"site_files":7,"site_folders":8,"storage_megabytes":9}}}"#,
        )
        .unwrap();
        let groups: Vec<_> = writes.iter().map(|write| write.1).collect();
        assert_eq!(
            groups,
            [
                "anonymous-sites",
                "archives",
                "blocklist",
                "lifetimes",
                "quotas",
                "texts"
            ]
        );
        assert!(writes[0].2.contains("\"max_days\":7"));
        assert!(writes[1].2.contains("\"ratio\":50"));
        assert!(writes[2].2.contains("\"texts\":7"));
        assert!(writes[3].2.contains("\"grace_days\":3"));
        assert!(writes[4].2.contains("\"sites_per_account\":5"));
    }

    #[test]
    fn the_file_sets_the_tokens_group() {
        let writes =
            parse_file(br#"{"version":1,"settings":{"tokens":{"admin_max_days":30}}}"#).unwrap();
        assert_eq!(
            writes,
            vec![(KIND, "tokens", "{\"admin_max_days\":30}".to_owned())]
        );
        assert_eq!(limits_of(&writes).admin_max_days, 30);
        assert_eq!(limits_of(&[]), TokenLimits::default());
        assert_eq!(
            invalid(&json!({"version": 1, "settings": {"tokens": {"admin_max_days": 0}}})),
            vec![(
                "/settings/tokens/admin_max_days".to_owned(),
                FieldErrorCode::InvalidValue
            )]
        );
    }

    #[test]
    fn a_database_with_data_is_skipped() {
        let (_dir, db) = database();
        let ctx = stuffcloud_db::WriteContext {
            now: 1,
            actor: None,
            dry_run: false,
        };
        let _ = db
            .put(
                KIND,
                "reserved-names",
                "{\"names\":[]}",
                &stuffcloud_db::Preconditions::default(),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            run(&db, None, None, 2).unwrap(),
            BootstrapReport::SkippedNotEmpty
        );
    }
}
