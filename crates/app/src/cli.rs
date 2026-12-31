//! The command line of the `stuffcloud-app` binary.
//!
//! ```text
//! stuffcloud-app [serve]     run the API (configuration from the environment)
//! stuffcloud-app healthcheck exit 0 when the local API is ready (container health check)
//! stuffcloud-app openapi     print the OpenAPI document (CI drift check)
//! stuffcloud-app permissions print the permission matrix and route table (docs/api/permissions.md)
//! stuffcloud-app caddyfile  print the generated part of the Caddy configuration (docker/caddy/serving.caddy)
//! stuffcloud-app reset-link <login>
//!                            print a password reset link for an account (break-glass: works
//!                            without an admin session and without e-mail; configuration from
//!                            the environment, the database must be migrated)
//! stuffcloud-app 2fa-status <login>
//!                            print the second factor of an account (the authenticator, the
//!                            number of passkeys, the recovery codes left, the wrong codes in a row and in the last 24
//!                            hours and whether the authenticator app is paused, capped or
//!                            locked; never a secret)
//! stuffcloud-app 2fa-reset <login>
//!                            switch the second factor of an account off, remove its passkeys,
//!                            clear its count of wrong codes and end its sessions (break-glass:
//!                            the person lost the app, the passkeys and the recovery codes, or
//!                            the app is locked)
//! stuffcloud-app sign-in-changes <login>
//!                            the last changes to the passkeys, the authenticator app, the
//!                            recovery codes and the password of an account (ADR 0040), as its
//!                            owner sees them on the account page
//! stuffcloud-app passkey list <login>
//! stuffcloud-app passkey get <login> <id>
//! stuffcloud-app passkey rename <login> <id> <name> [--dry-run]
//! stuffcloud-app passkey delete <login> <id> [--dry-run]
//!                            passkeys of any account, as the operator (A-04): the same
//!                            documents as the API, never a key; `delete` ends every session of
//!                            the account and refuses its last way to log in
//! stuffcloud-app token list [<login>]
//! stuffcloud-app token get <login> <name>
//! stuffcloud-app token put <login> <name> [--scope <scope>]... [--expires <time>] [--dry-run]
//! stuffcloud-app token rotate <login> <name> [--dry-run]
//! stuffcloud-app token revoke <login> <name> [--dry-run]
//! stuffcloud-app token revoke-all <login> [--dry-run]
//!                            API tokens of any account, as the operator (A-08): the same
//!                            documents as the API, as JSON on stdout; the secret only in the
//!                            answer of `put` (when it creates the token) and `rotate`. A secret
//!                            is never an argument. `revoke` and `rotate` also revoke the tokens
//!                            the token made, and `revoke-all` every token of the account and
//!                            what they made (#299).
//! stuffcloud-app service-account list
//! stuffcloud-app service-account get <login>
//! stuffcloud-app service-account put <login> <user|moderator|admin> [--dry-run]
//! stuffcloud-app service-account delete <login> [--dry-run]
//!                            service accounts (tokens only, no password)
//! stuffcloud-app audit list [--actor <actor>] [--action <action>] [--kind <kind>] [--key <key>]
//!                          [--category <resource|security>] [--from <time>] [--until <time>]
//!                          [--limit <n>] [--after <id>]
//!                            the audit log, newest first (A-09, ADR 0035)
//! stuffcloud-app secrets generate-key <id>
//!                            print a new line for the secrets key file (STUFFCLOUD_SECRETS_KEY_FILE);
//!                            nothing is stored
//! stuffcloud-app secrets status
//!                            how many stored secrets are encrypted under which key, and which
//!                            cannot be used (never a value or a key)
//! stuffcloud-app secrets rewrap [--dry-run]
//!                            encrypt every stored secret under the first key of the key file; safe
//!                            to repeat. Restart the app with the new key file first
//! stuffcloud-app settings get <group>
//! stuffcloud-app settings put <group> [--managed <true|false>] [--dry-run] < document.json
//! stuffcloud-app settings delete <group> [--dry-run]
//!                            the settings groups (A-09, ADR 0038): `put` reads the document of the API
//!                            from stdin, `delete` goes back to the defaults; `--managed` sets or
//!                            clears the mark "managed as code" (ADR 0010 addendum). Texts above 2000
//!                            `text_kilobytes` need more memory, up to 40 MB for each 1000 more (ADR 0067)
//! stuffcloud-app limits get <login>
//! stuffcloud-app limits put <login> [--dry-run] < document.json
//! stuffcloud-app usage list [--after <next>] [--limit <n>]
//! stuffcloud-app usage disk
//! stuffcloud-app zone list
//! stuffcloud-app zone get <domain>
//! stuffcloud-app zone put <domain> [--managed <true|false>] [--dry-run] < document.json
//! stuffcloud-app zone delete <domain> [--dry-run]
//! stuffcloud-app zone held-names <domain> [--after <name>] [--limit <n>]
//! stuffcloud-app zone release-name <domain> <name> [--former-app] [--dry-run]
//!                            the zones that sites are hosted on (H-02, ADR 0047): `put` reads the document of the
//!                            API from stdin; a change that sites are in the way of is refused with their list
//! stuffcloud-app site list [--after <id>] [--limit <n>] [--hosting allowed|lost]
//! stuffcloud-app site get <id>
//! stuffcloud-app site take-down <id> [--dry-run]
//! stuffcloud-app site appeal <id> [--dry-run] < <document>
//! stuffcloud-app site delete <id> [--dry-run]
//! stuffcloud-app site check-archive <file>
//!                            everybody's sites (H-05, ADR 0057). The running app deletes the files of a deleted site
//!                            within a minute; files are sent through the API only
//! stuffcloud-app site set-password <id> [--dry-run] < <document>
//! stuffcloud-app site remove-password <id> [--dry-run]
//!                            the password of a site (H-04, ADR 0063), as the document of the API on stdin
//! stuffcloud-app site set-edit-link <id> [--dry-run]
//! stuffcloud-app site remove-edit-link <id> [--dry-run]
//!                            the edit link of a text (#51, ADR 0069): whoever has it changes the text. A new one ends the one
//!                            before; it is shown once
//! stuffcloud-app site replace-keys [--dry-run]
//!                            every visitor of a site with a password has to give it again: after a restore of the
//!                            whole server, or when somebody may have read the keys (docs/EDGE.md)
//! stuffcloud-app site settle-texts read [--dry-run]
//!                            all texts that can be read once and that nobody has read count as read (#53, ADR 0074): after a
//!                            restore, because the copy does not know which were read since (docs/EDGE.md)
//! stuffcloud-app site settle-texts unread [--dry-run]
//!                            nobody has read the texts that nobody gets for now, because the app could not know: after a move to
//!                            another server, and never after an older database was put back (docs/EDGE.md)
//! stuffcloud-app report list [--state open|handled] [--after <id>] [--limit <n>]
//! stuffcloud-app report get <id>
//! stuffcloud-app report handle <id> [--dry-run] < <document>
//! stuffcloud-app report ban-owner <id> [--dry-run] < <document>
//! stuffcloud-app site-block list [--appealed <true|false>] [--after <id>] [--limit <n>]
//! stuffcloud-app site-block get <id|address>
//! stuffcloud-app site-block put <id|address> [--dry-run] < <document>
//! stuffcloud-app site-block remove <id|address> [--dry-run]
//!                            reports about sites and the sites that moderators took down (H-11, ADR 0082 and 0084): `handle`,
//!                            `ban-owner` (`{"reason": "..."}`) and `put` read the document of the API from stdin
//!                            (`{"take_down": true, "note": "..."}`)
//! stuffcloud-app blocklist list [--kind <sha256|path|text>] [--after <id>] [--limit <n>]
//! stuffcloud-app blocklist get <entry>
//! stuffcloud-app blocklist put <entry> [--managed <true|false>] [--dry-run] < <document>
//! stuffcloud-app blocklist remove <entry> [--dry-run]
//! stuffcloud-app blocklist remove-site <id> [--dry-run]
//!                            what no site may have (ADR 0084): `sha256:<hash>`, `path:<pattern>` or `text:<text>`; `put` reads
//!                            `{"reason": "...", "site": null}` from stdin, `remove-site` takes away what came from one site
//! stuffcloud-app user list [--search <text>] [--role <role>] [--state <active|disabled>]
//!                          [--limit <n>] [--after <login>]
//! stuffcloud-app user get <login>
//! stuffcloud-app user put <login> <user|moderator|admin> <active|disabled> [--dry-run]
//!                            the accounts of persons (A-09): their role, and disabling or
//!                            enabling them; the last admin who can log in stays. Service accounts and
//!                            their tokens stay too: when an admin goes because of a leak, look at
//!                            those in `service_accounts_to_check` of the answer
//! stuffcloud-app user export <login>
//!                            everything stored about the account of a person, as one JSON document (A-11),
//!                            for somebody who asks the operator for it. Without the files of its sites, which no
//!                            command opens; the document says so
//! stuffcloud-app user delete <login> [--dry-run]
//!                            delete the account of a person with everything stored about it, for good (A-11,
//!                            docs/ACCOUNT-DATA.md); the last admin who can log in stays. No mail is sent. Without
//!                            STUFFCLOUD_SITES_DIR an account stays while files of its sites are there (#527)
//! stuffcloud-app user allow-reset-links <login> [--dry-run]
//!                            reset links of an admin and by mail work again for an account that was an
//!                            admin (#388, ADR 0037); no route does this
//! stuffcloud-app user release <login> [--dry-run]
//!                            the whole time to set up a second factor again, for an account that is locked because that time
//!                            is over (#566, ADR 0080); its sessions from before end
//! stuffcloud-app user sign-in <login> [any|provider-only [--dry-run]]
//!                            how the person logs in (#526, ADR 0081): provider-only removes the password, the passkeys, the
//!                            authenticator app and the reset link for good and leaves the sign-in provider; any lifts that, and
//!                            reset-link then gives the account a password: the way back when the provider is gone
//! stuffcloud-app invitation list
//! stuffcloud-app invitation create [--email <address>] [--hours <n>]
//! stuffcloud-app invitation revoke <id>
//!                            the invitations to register (A-03); `create` prints the link once
//! stuffcloud-app version     print the version
//! ```
//!
//! These host commands are the command line of this phase (ADR 0020 point 12, ADR 0023): they
//! work on the database of the host, so they need a shell on it, and they cover every token,
//! service-account, account, settings, zone, admin operation on sites, audit log and passkey (but not the ceremonies, which need a browser) operation
//! of the API (tests keep them in step with the OpenAPI document).
//! The `stuffcloud` client over the API (H-13, #57) takes them over.
//!
//! A command that changes a zone, or takes sites away with an account, brings the route files to the new state itself
//! (`STUFFCLOUD_ROUTES_DIR`, ADR 0050), and fails when a site stays. Without that variable it changes the database only,
//! and warns about it. The same for the file of `edge` (`STUFFCLOUD_EDGE_DIR`, ADR 0063) when sites have a password.
//!
//! Exit codes: `0` success, `1` failure (configuration, database, bootstrap, server, not
//! healthy), `2` usage error.

#[path = "cli_secrets.rs"]
mod secrets;

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use stuffcloud_db::{Database, DbError, Served, SiteFiles, served};

use stuffcloud_core::account::{Login, PasswordContext, PasswordProblem};
use stuffcloud_core::api_token::{ApiSecret, ServiceAccountSpec, TokenSpec};
use stuffcloud_core::body::Writable;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::second_factor::{CAP_WRONG_CODES, Standing, Window, standing};
use stuffcloud_core::session::Role;
use stuffcloud_db::files::{exposed_file, exposed_files};
use stuffcloud_db::{NewAccount, Preconditions, SecondFactorStatus, TotpState, WriteContext};
use stuffcloud_mail::SmtpTransport;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::access::{MatrixPolicy, permissions_markdown, verify};
use crate::accounts::Accounts;
use crate::auth::AuthSettings;
use crate::config::{self, Config, Environment, ProcessEnvironment};
use crate::connections::{self, ConnectionLimits, Connections};
use crate::edge_file::{lacks_edge, lends_own_group, others_may_write};
use crate::hosting::Hosting;
use crate::invitations::{Issued, issue_reset_link};
use crate::mail::{Delivery, Mailer, QUEUE_CAPACITY};
use crate::maintenance::{PURGE_INTERVAL, forget_future_logins, spawn_purger};
use crate::password::{Blocklist, Passwords};
use crate::problem::Problem;
use crate::report_files::{ReportFiles, TAKE_EVERY, spawn_report_keeper};
use crate::secrets::{KEY_FILE_VARIABLE, Stored, Vault, log_problems, protect_totp};
use crate::site_passwords::not_configured;
use crate::site_routes::{CHECK_EVERY, SiteRoutes, TICK, spawn_keeper};
use crate::site_work::{self, report_hosting, spawn_store_keeper, spawn_time_keeper};
use crate::state::{AppState, Clock, SystemClock};
use crate::stranded::{AffectedSites, check_app_address, report_site_settings};
use crate::text_reads::lacks_marks;
use crate::tokens::issued;
use crate::tokens::{self, Grantor, Owner, TokenRequest, new_secret};
use crate::{
    bootstrap, cli_audit, cli_blocklist, cli_identities, cli_invitations, cli_limits, cli_reports,
    cli_sessions, cli_settings, cli_sign_in_changes, cli_sites, cli_usage, cli_user, cli_zones,
    openapi, server, telemetry,
};

/// Success.
pub const EXIT_OK: u8 = 0;
/// Failure.
pub const EXIT_FAILURE: u8 = 1;
/// Usage error.
pub const EXIT_USAGE: u8 = 2;

/// How long the health check waits for a connection and an answer.
pub const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(3);

const USAGE: &str = "usage: stuffcloud-app [serve | healthcheck | openapi | permissions | caddyfile | reset-link <login> | 2fa-status <login> | 2fa-reset <login> | sign-in-changes <login> | passkey list <login> | passkey get <login> <id> | passkey rename <login> <id> <name> [--dry-run] | passkey delete <login> <id> [--dry-run] | identity list <login> | identity unlink <login> <id> [--dry-run] | session list <login> | session end <login> <id> | session end-all <login> [--revoke-tokens] [--end-edit-links] | token list [<login>] | token get <login> <name> | token put <login> <name> [--scope <scope>]... [--expires <time>] [--dry-run] | token rotate <login> <name> [--dry-run] | token revoke <login> <name> [--dry-run] | token revoke-all <login> [--dry-run] | service-account list | service-account get <login> | service-account put <login> <role> [--dry-run] | service-account delete <login> [--dry-run] | user list [--search <text>] [--role <role>] [--state <state>] [--limit <n>] [--after <login>] | user get <login> | user put <login> <role> <state> [--dry-run] | user export <login> | user delete <login> [--dry-run] | user allow-reset-links <login> [--dry-run] | user release <login> [--dry-run] | user sign-in <login> [any|provider-only [--dry-run]] | invitation list | invitation create [--email <address>] [--hours <n>] | invitation revoke <id> | audit list [--actor <actor>] [--action <action>] [--kind <kind>] [--key <key>] [--category <category>] [--from <time>] [--until <time>] [--limit <n>] [--after <id>] | settings get <group> | settings put <group> [--managed <true|false>] [--dry-run] < <document> | settings delete <group> [--dry-run] | limits get <login> | limits put <login> [--dry-run] < <document> | usage list [--after <next>] [--limit <n>] | usage disk | zone list | zone get <domain> | zone put <domain> [--managed <true|false>] [--dry-run] < <document> | zone delete <domain> [--dry-run] | zone held-names <domain> [--after <name>] [--limit <n>] | zone release-name <domain> <name> [--former-app] [--dry-run] | site list [--after <id>] [--limit <n>] [--hosting allowed|lost] | site get <id> | site take-down <id> [--dry-run] | site delete <id> [--dry-run] | site appeal <id> [--dry-run] < <document> | site set-password <id> [--dry-run] < <document> | site remove-password <id> [--dry-run] | site set-edit-link <id> [--dry-run] | site remove-edit-link <id> [--dry-run] | site replace-keys [--dry-run] | site settle-texts read [--dry-run] | site settle-texts unread [--dry-run] | site check-archive <file> | report list [--state open|handled] [--after <id>] [--limit <n>] | report get <id> | report handle <id> [--dry-run] < <document> | report ban-owner <id> [--dry-run] < <document> | site-block list [--appealed <true|false>] [--after <id>] [--limit <n>] | site-block get <id|address> | site-block put <id|address> [--dry-run] < <document> | site-block remove <id|address> [--dry-run] | blocklist list [--kind <kind>] [--after <id>] [--limit <n>] | blocklist get <entry> | blocklist put <entry> [--managed <true|false>] [--dry-run] < <document> | blocklist remove <entry> [--dry-run] | blocklist remove-site <id> [--dry-run] | secrets generate-key <id> | secrets status | secrets rewrap [--dry-run] | version]\n\nsettings put texts: texts above 2000 text_kilobytes need more memory of the server, up to 40 MB for each 1000 more";

/// Runs the command given by `args` (without the program name).
pub fn run<E: Environment + ?Sized>(
    args: &[String],
    env: &E,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match args {
        [] => serve(env, err),
        [command] => match command.as_str() {
            "serve" => serve(env, err),
            "healthcheck" => healthcheck(env, err),
            "openapi" => print_openapi(out, err),
            "permissions" => print_permissions(out),
            "caddyfile" => {
                let _ignored = out.write_all(stuffcloud_core::caddy::serving().as_bytes());
                EXIT_OK
            }
            "version" | "--version" => {
                report(
                    out,
                    &format!("stuffcloud-app {}", env!("CARGO_PKG_VERSION")),
                );
                EXIT_OK
            }
            "help" | "--help" | "-h" => {
                report(out, USAGE);
                EXIT_OK
            }
            _ => usage(err),
        },
        [command, login] if command == "reset-link" => reset_link_command(env, login, out, err),
        [command, login] if command == "2fa-status" => {
            second_factor_command(env, login, SecondFactorAction::Status, out, err)
        }
        [command, login] if command == "2fa-reset" => {
            second_factor_command(env, login, SecondFactorAction::Reset, out, err)
        }
        [command, login] if command == "sign-in-changes" => {
            opened_command(env, |open| cli_sign_in_changes::work(open, login), out, err)
        }
        [command, rest @ ..] if command == "passkey" => match arguments(rest) {
            None => usage(err),
            Some(parsed) => finish(passkey_commands::work(env, &parsed), out, err),
        },
        [command, rest @ ..] if command == "identity" => {
            opened_command(env, |open| cli_identities::work(open, rest), out, err)
        }
        [command, rest @ ..] if command == "session" => session_command(env, rest, out, err),
        [command, rest @ ..] if command == "token" => {
            resource_command(env, rest, token_work, out, err)
        }
        [command, rest @ ..] if command == "service-account" => {
            resource_command(env, rest, service_account_work, out, err)
        }
        [command, rest @ ..] if command == "secrets" => secrets::command(env, rest, out, err),
        [command, rest @ ..] if command == "audit" => {
            opened_command(env, |open| cli_audit::work(open, rest), out, err)
        }
        [command, rest @ ..] if command == "invitation" => {
            opened_command(env, |open| cli_invitations::work(open, rest), out, err)
        }
        [command, rest @ ..] if command == "settings" => opened_command(
            env,
            |open| cli_settings::work(open, &Vault::from_env(env), rest, &mut std::io::stdin()),
            out,
            err,
        ),
        [command, rest @ ..] if command == "limits" => opened_command(
            env,
            |open| cli_limits::work(open, rest, &mut std::io::stdin()),
            out,
            err,
        ),
        [command, action] if command == "usage" && action == "disk" => {
            finish(cli_usage::disk(env), out, err)
        }
        [command, action, rest @ ..] if command == "usage" && action == "list" => {
            opened_command(env, |open| cli_usage::list(open, rest), out, err)
        }
        [command, rest @ ..] if command == "zone" => opened_command(
            env,
            |open| cli_zones::work(open, rest, &mut std::io::stdin()),
            out,
            err,
        ),
        [command, rest @ ..]
            if ["site", "report", "site-block", "blocklist"].contains(&command.as_str()) =>
        {
            site_command(env, command, rest, out, err)
        }
        [command, action, login] if command == "user" && action == "export" => {
            // It writes itself, piece by piece: the audit rows of a year are too many for one text.
            finish_written(
                with_opener(env, |open| cli_user::export(open, login, out)),
                err,
            )
        }
        [command, rest @ ..] if command == "user" => {
            opened_command(env, |open| cli_user::work(open, rest), out, err)
        }
        _ => usage(err),
    }
}

/// Runs a command about sites (`site`), what was reported about them (`report`), those that are blocked (`site-block`) or what
/// none may have (`blocklist`).
fn site_command<E: Environment + ?Sized>(
    env: &E,
    command: &str,
    rest: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    opened_command(
        env,
        |open| match command {
            "site" => {
                let passwords = || passwords_of_sites(env);
                cli_sites::work(open, &passwords, rest, &mut std::io::stdin())
            }
            "report" => {
                let config = config::from_env(env).map_err(|errors| errors.to_string())?;
                let intake = ReportFiles::new(config.edge_reports_dir).intake();
                cli_reports::report(open, intake, rest, &mut std::io::stdin())
            }
            "blocklist" => cli_blocklist::work(open, rest, &mut std::io::stdin()),
            _ => cli_reports::site_block(open, rest, &mut std::io::stdin()),
        },
        out,
        err,
    )
}

/// What a command that writes answers before the first start has succeeded.
const NOT_BOOTSTRAPPED: &str = "nothing was written: the instance has not completed its first start, which creates its first admin, its token and its settings and only does so in an empty database; start the app, correct what it reports if it stops, then run the command again";

/// Why a token, service-account or passkey command did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommandError {
    /// The arguments are not a command: print the usage (exit 2).
    Usage,
    /// A sentence for the operator (exit 1).
    Failed(String),
}

impl From<String> for CommandError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// The arguments of a token, service-account or passkey command: positional words and options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Arguments {
    words: Vec<String>,
    scopes: Vec<String>,
    expires: Option<String>,
    dry_run: bool,
}

/// Splits arguments into words and the options `--scope <scope>` (repeatable), `--expires
/// <time>` and `--dry-run`; `None` for an unknown option or one without its value.
fn arguments(args: &[String]) -> Option<Arguments> {
    let mut parsed = Arguments::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--dry-run" => parsed.dry_run = true,
            "--scope" => parsed.scopes.push(rest.next()?.clone()),
            "--expires" => parsed.expires = Some(rest.next()?.clone()),
            option if option.starts_with("--") => return None,
            word => parsed.words.push(word.to_owned()),
        }
    }
    Some(parsed)
}

/// A problem as one sentence for the operator, with every invalid field and every site in the way.
pub(crate) fn problem_text(problem: &Problem) -> String {
    let body = problem.body();
    let mut text = format!("{} ({})", body.title, body.status);
    if let Some(detail) = body.detail {
        text.push_str(": ");
        text.push_str(&detail);
    }
    for error in body.errors {
        text.push_str("\n  ");
        text.push_str(&error.to_string());
    }
    for line in body.affected_sites.iter().flat_map(AffectedSites::lines) {
        text.push_str("\n  ");
        text.push_str(&line);
    }
    text
}

/// Pretty JSON of an answer (the documents of the API).
pub(crate) fn json<T: serde::Serialize>(value: &T) -> Result<String, CommandError> {
    serde_json::to_string_pretty(value)
        .map_err(|error| CommandError::Failed(format!("cannot render the answer: {error}")))
}

/// Opens the migrated database of the configuration.
fn open_database<E: Environment + ?Sized>(env: &E) -> Result<Database, String> {
    let config = config::from_env(env).map_err(|errors| errors.to_string())?;
    let path = config.database_path();
    let db = Database::open(&path)
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    db.check_schema()
        .map_err(|error| format!("the database is not ready (start the app once): {error}"))?;
    Ok(db)
}

/// Opens the database for a command that writes. It refuses while the first start is still to
/// come or failed, for example on its bootstrap file: the bootstrap applies only to an empty
/// database, so one write now would leave the instance without its first admin, its token and its
/// settings (#348). `reset-link` and `2fa-reset` need no such check: they write only to an
/// account, and an instance that has one is past this.
fn open_for_writing<E: Environment + ?Sized>(env: &E) -> Result<Database, String> {
    let db = open_database(env)?;
    if db
        .awaits_bootstrap()
        .map_err(|error| format!("cannot read the database: {error}"))?
    {
        return Err(NOT_BOOTSTRAPPED.to_owned());
    }
    Ok(db)
}

/// The write context of a command: now, no account as the actor (the operator), the dry run.
pub(crate) fn operator_context(dry_run: bool) -> WriteContext {
    WriteContext {
        now: SystemClock.now_millis(),
        actor: None,
        dry_run,
    }
}

/// Opens the database when a command needs it (so a usage error never touches it): to read, or to
/// write.
pub(crate) struct Opener<'a> {
    pub(crate) read: &'a dyn Fn() -> Result<Database, String>,
    pub(crate) write: &'a dyn Fn() -> Result<Database, String>,
    /// The origin of the app address, for links.
    pub(crate) app: &'a dyn Fn() -> Result<Origin, String>,
    /// What becomes of the files of a deleted account, by the variables of this command.
    pub(crate) site_files: &'a dyn Fn() -> Result<SiteFiles, String>,
}

/// Runs a `session` command, with the timeouts of the deployment.
fn session_command<E: Environment + ?Sized>(
    env: &E,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let timeouts = || {
        config::from_env(env)
            .map(|config| config.session)
            .map_err(|errors| errors.to_string())
    };
    opened_command(
        env,
        |open| cli_sessions::work(open, &timeouts, args),
        out,
        err,
    )
}

/// The work of a token or service-account command: the answer as text.
type Work = fn(&Opener<'_>, &Arguments) -> Result<String, CommandError>;

/// Runs a token or service-account command and prints its answer.
fn resource_command<E: Environment + ?Sized>(
    env: &E,
    args: &[String],
    work: Work,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let Some(parsed) = arguments(args) else {
        return usage(err);
    };
    opened_command(env, |open| work(open, &parsed), out, err)
}

/// Runs a command that opens the database itself, once its arguments are known to be right.
fn with_opener<E: Environment + ?Sized, T>(env: &E, work: impl FnOnce(&Opener<'_>) -> T) -> T {
    work(&Opener {
        read: &|| open_database(env),
        write: &|| open_for_writing(env),
        app: &|| {
            config::from_env(env)
                .map(|config| config.app_url.origin().clone())
                .map_err(|errors| errors.to_string())
        },
        site_files: &|| {
            config::from_env(env)
                .map(|config| Hosting::new(config.sites_dir).site_files())
                .map_err(|errors| errors.to_string())
        },
    })
}

/// [`with_opener`] for a command with an answer, which is printed.
pub(crate) fn opened_command<E: Environment + ?Sized>(
    env: &E,
    work: impl FnOnce(&Opener<'_>) -> Result<String, CommandError>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let before = served();
    let code = finish(with_opener(env, work), out, err);
    if served() == before {
        return code;
    }
    match follow_routes(env, before) {
        Ok(None) => code,
        Ok(Some(warning)) => {
            // A command that found nothing to do its work on has said so.
            if code == EXIT_OK {
                report(err, warning);
            }
            code
        }
        Err(sentence) => {
            report(err, &sentence);
            EXIT_FAILURE
        }
    }
}

/// What a command says that changed zones or sites, or found them as they should be, and knows no directory of the
/// routes. No error: an instance may serve no sites at all.
const ROUTES_NOT_CHANGED: &str = "warning: STUFFCLOUD_ROUTES_DIR is not set for this command, so it did not touch what the web server serves; a running app that has the variable does that within a minute, otherwise nothing does (docs/adr/0050-routes-follow-the-database.md)";

/// The same for the file of `edge`, when there are sites with a password.
const EDGE_NOT_CHANGED: &str = "warning: STUFFCLOUD_EDGE_DIR is not set for this command, so edge does not know about it yet; a running app that has the variable tells it within a minute, otherwise nothing does (docs/EDGE.md)";

/// The same for the marks of the texts that can be read once.
const MARKS_NOT_KNOWN: &str = "warning: STUFFCLOUD_EDGE_MARKS_DIR is not set for this command, so it does not know which texts were read since the app looked last; a running app that has the variable does (docs/EDGE.md)";

/// What hashes the passwords of sites on the host, with the settings of the deployment.
pub(crate) fn passwords_of_sites<E: Environment + ?Sized>(env: &E) -> Result<Passwords, String> {
    let config = config::from_env(env).map_err(|errors| errors.to_string())?;
    if !config.site_routes().can_protect() {
        return Err(problem_text(&not_configured()));
    }
    passwords(&config)
}

/// The routes of the sites after a command that had to do with zones or sites: this process makes them itself, the
/// app may not run (ADR 0050). `before` is [`served`] from before the command. The answer is a warning when it does not know where
/// they are, or where the file of `edge` is.
fn follow_routes<E: Environment + ?Sized>(
    env: &E,
    before: Served,
) -> Result<Option<&'static str>, String> {
    let config = config::from_env(env).map_err(|errors| errors.to_string())?;
    let routes = config.site_routes();
    if !routes.enabled() {
        return Ok(Some(ROUTES_NOT_CHANGED));
    }
    let db = open_database(env)?;
    routes
        .follow(&db, before)
        .map(|()| {
            if lacks_edge(&routes, &db) {
                Some(EDGE_NOT_CHANGED)
            } else {
                lacks_marks(&routes, &db).then_some(MARKS_NOT_KNOWN)
            }
        })
        .map_err(|sentence| {
            let standing = routes.standing();
            let reason = standing.unchecked.or(standing.error).unwrap_or_default();
            format!("{sentence}: {reason}")
        })
}

/// Takes the sites offline whose days without the right to host ended while the app did not run (ADR 0078), before anything is
/// written for the web server. An error is no reason to refuse the start: the time keeper tries again within a minute, and until then
/// the sites whose days are over are left out. No days begin here: the clock may not be set yet.
fn settle_hosting(db: &Database, now: i64) {
    match db.settle_hosting(now, false) {
        Ok(pass) => {
            let _said = report_hosting(&pass);
        }
        Err(error) => {
            tracing::error!(target: "stuffcloud::hosting", %error, "cannot look for sites whose owners may not host them any more; trying again soon");
        }
    }
}

/// The routes at the start, after a look at which sites are still to be served. Whatever goes wrong is in the log and in the readiness; the app starts, because
/// without it nobody could take a site down.
fn start_routes(config: &Config, db: &Database, now: i64) -> Arc<SiteRoutes> {
    settle_hosting(db, now);
    let routes = config.site_routes();
    if routes.enabled() {
        let _said = routes.apply(db);
        let _warned = warn_about_group_of_edge(config.edge_dir.as_deref());
        let _warned = warn_about_writers_for_edge(config.edge_dir.as_deref());
        if lacks_edge(&routes, db) {
            tracing::warn!(
                target: "stuffcloud::routes",
                "there are sites with a password, but STUFFCLOUD_EDGE_DIR is not set: edge learns nothing about them any more, so nobody gets in, or whoever knows an old password (docs/EDGE.md)"
            );
        }
        let _warned = warn_about_unknown_texts(db);
        if lacks_marks(&routes, db) {
            tracing::warn!(
                target: "stuffcloud::routes",
                "there are texts that can be read once, but STUFFCLOUD_EDGE_MARKS_DIR is not set: nobody can read them (docs/EDGE.md)"
            );
        }
    } else {
        let _warned = warn_about_zones_without_routes(db);
    }
    Arc::new(routes)
}

/// Logs a warning when `edge` has no group of its own (docs/EDGE.md). Returns whether it did.
fn warn_about_group_of_edge(directory: Option<&Path>) -> bool {
    let lent = directory.is_some_and(lends_own_group);
    if lent {
        tracing::warn!(
            target: "stuffcloud::routes",
            "the directory of STUFFCLOUD_EDGE_DIR belongs to the group of app itself, so edge has to run with it: give the directory to a group of its own, and app that group as an additional one (docs/EDGE.md)"
        );
    }
    lent
}

/// Logs a warning when others than `app` may write into the directory of the file. Returns whether it did.
fn warn_about_writers_for_edge(directory: Option<&Path>) -> bool {
    let open = directory.is_some_and(others_may_write);
    if open {
        tracing::warn!(
            target: "stuffcloud::routes",
            "the directory of STUFFCLOUD_EDGE_DIR can be written by its group or by everybody, so others could replace the file with the site passwords: give it the mode 0750 (docs/EDGE.md)"
        );
    }
    open
}

/// Logs a warning while nobody gets texts because nobody knows whether they were read. Returns whether it did.
pub(crate) fn warn_about_unknown_texts(db: &Database) -> bool {
    let texts = db.unknown_texts().unwrap_or_default();
    if texts > 0 {
        tracing::warn!(
            target: "stuffcloud::routes",
            texts,
            "nobody knows whether these texts that can be read once were read, so nobody gets them: say what they are with `stuffcloud-app site settle-texts read` or `unread` (docs/EDGE.md)"
        );
    }
    texts > 0
}

/// Logs a warning when there are zones and nowhere to write their routes. Returns whether it did.
fn warn_about_zones_without_routes(db: &Database) -> bool {
    let zones = db.zones().is_ok_and(|zones| !zones.is_empty());
    if zones {
        tracing::warn!(
            target: "stuffcloud::routes",
            "there are zones, but STUFFCLOUD_ROUTES_DIR is not set: the web server learns nothing about their sites (docs/adr/0050-routes-follow-the-database.md)"
        );
    }
    zones
}

/// Prints the answer of a command, or why there is none, and says how it ended.
fn finish(result: Result<String, CommandError>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    finish_written(result.map(|text| report(out, &text)), err)
}

/// [`finish`] for a command that wrote its answer already.
fn finish_written(result: Result<(), CommandError>, err: &mut dyn Write) -> u8 {
    match result {
        Ok(()) => EXIT_OK,
        Err(CommandError::Usage) => usage(err),
        Err(CommandError::Failed(message)) => {
            report(err, &message);
            EXIT_FAILURE
        }
    }
}

/// `stuffcloud-app token ...`.
fn token_work(open: &Opener<'_>, args: &Arguments) -> Result<String, CommandError> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let has_options = !args.scopes.is_empty() || args.expires.is_some();
    let now = SystemClock.now_millis();
    let request = |login: &str, name: &str| TokenRequest {
        owner: Owner::Login(login.to_owned()),
        name: name.to_owned(),
        grantor: Grantor::Operator,
        preconditions: Preconditions::default(),
        ctx: operator_context(args.dry_run),
    };
    match *words.as_slice() {
        ["list"] if !has_options && !args.dry_run => json(
            &tokens::list_tokens(&(open.read)()?, None, now)
                .map_err(|problem| problem_text(&problem))?,
        ),
        ["list", login] if !has_options && !args.dry_run => json(
            &tokens::list_tokens(&(open.read)()?, Some(&Owner::Login(login.to_owned())), now)
                .map_err(|problem| problem_text(&problem))?,
        ),
        ["get", login, name] if !has_options && !args.dry_run => json(
            &tokens::read_token(&(open.read)()?, &Owner::Login(login.to_owned()), name, now)
                .map_err(|problem| problem_text(&problem))?,
        ),
        ["put", login, name] => {
            let spec = TokenSpec {
                scopes: args.scopes.clone(),
                expires_at: args.expires.clone().filter(|text| text != "never"),
            };
            let invalid = spec.validate();
            if !invalid.is_empty() {
                return Err(problem_text(&Problem::validation(invalid)).into());
            }
            let secret = new_secret().map_err(|problem| problem_text(&problem))?;
            json(
                &tokens::put_token(&(open.write)()?, &request(login, name), &spec, &secret)
                    .map_err(|problem| problem_text(&problem))?,
            )
        }
        ["rotate", login, name] if !has_options => {
            let secret = new_secret().map_err(|problem| problem_text(&problem))?;
            json(
                &tokens::rotate_token(&(open.write)()?, &request(login, name), &secret)
                    .map_err(|problem| problem_text(&problem))?,
            )
        }
        ["revoke", login, name] if !has_options => json(
            &tokens::revoke_token(&(open.write)()?, &request(login, name))
                .map_err(|problem| problem_text(&problem))?,
        ),
        ["revoke-all", login] if !has_options => json(
            &tokens::revoke_all_tokens(
                &(open.write)()?,
                &Owner::Login(login.to_owned()),
                &operator_context(args.dry_run),
            )
            .map_err(|problem| problem_text(&problem))?,
        ),
        _ => Err(CommandError::Usage),
    }
}

/// `stuffcloud-app service-account ...`.
fn service_account_work(open: &Opener<'_>, args: &Arguments) -> Result<String, CommandError> {
    if !args.scopes.is_empty() || args.expires.is_some() {
        return Err(CommandError::Usage);
    }
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match *words.as_slice() {
        ["list"] if !args.dry_run => json(
            &tokens::list_service_accounts(&(open.read)()?)
                .map_err(|problem| problem_text(&problem))?,
        ),
        ["get", login] if !args.dry_run => json(
            &tokens::read_service_account(&(open.read)()?, login)
                .and_then(|account| tokens::service_document(&account))
                .map_err(|problem| problem_text(&problem))?,
        ),
        ["put", login, role] => {
            let role = Role::parse(role).map_err(|_unknown| {
                CommandError::Failed(format!("{role:?} is not a role (user, moderator or admin)"))
            })?;
            json(
                &tokens::put_service_account(
                    &(open.write)()?,
                    login,
                    ServiceAccountSpec { role },
                    &Preconditions::default(),
                    &operator_context(args.dry_run),
                )
                .map_err(|problem| problem_text(&problem))?,
            )
        }
        ["delete", login] => json(
            &tokens::delete_service_account(
                &(open.write)()?,
                login,
                &Preconditions::default(),
                (open.site_files)()?,
                &operator_context(args.dry_run),
            )
            .map_err(|problem| problem_text(&problem))?,
        ),
        _ => Err(CommandError::Usage),
    }
}

/// `stuffcloud-app reset-link <login>`: a reset link straight from the database, for an
/// operator who has a shell on the host but no admin who can log in.
fn reset_link_command<E: Environment + ?Sized>(
    env: &E,
    login: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match reset_link(env, login) {
        Ok(lines) => {
            report(out, &lines);
            EXIT_OK
        }
        Err(message) => {
            report(err, &message);
            EXIT_FAILURE
        }
    }
}

/// The work of `reset-link`: the link and its expiry, or a sentence for the operator.
fn reset_link<E: Environment + ?Sized>(env: &E, login: &str) -> Result<String, String> {
    let config = config::from_env(env).map_err(|errors| errors.to_string())?;
    let login =
        Login::parse(login).map_err(|error| format!("{login:?} is not a login name: {error}"))?;
    let path = config.database_path();
    let db = Database::open(&path)
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    db.check_schema()
        .map_err(|error| format!("the database is not ready (start the app once): {error}"))?;
    match issue_reset_link(
        &db,
        config.app_url.origin(),
        &login,
        None,
        SystemClock.now_millis(),
    )
    .map_err(|error| error.to_string())?
    {
        Issued::Link(link) => Ok(format!(
            "{}\nvalid once until {} (an older link of the account no longer works)",
            link.link, link.expires_at
        )),
        Issued::UnknownUser => Err(format!("no account is named {:?}", login.as_str())),
        Issued::ServiceAccount => Err(format!(
            "{:?} is a service account, which has no password",
            login.as_str()
        )),
        // Only the API is refused links for admin accounts; the command line has no actor.
        Issued::AdminAccount | Issued::FormerAdmin => Err(format!(
            "{:?} is an admin account; its link was refused",
            login.as_str()
        )),
        Issued::Disabled => Err(format!(
            "{0:?} is disabled, and a link would not let it in; enable it first: stuffcloud-app user put {0} <role> active",
            login.as_str()
        )),
    }
}

/// What a second-factor command of the command line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SecondFactorAction {
    /// Print the state.
    Status,
    /// Switch the second factor off.
    Reset,
}

/// `stuffcloud-app 2fa-status <login>` and `2fa-reset <login>`: straight from the database, for
/// an operator who has a shell on the host (the person lost the app and the recovery codes).
fn second_factor_command<E: Environment + ?Sized>(
    env: &E,
    login: &str,
    action: SecondFactorAction,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match second_factor(env, login, action) {
        Ok(lines) => {
            report(out, &lines);
            EXIT_OK
        }
        Err(message) => {
            report(err, &message);
            EXIT_FAILURE
        }
    }
}

/// The work of `2fa-status` and `2fa-reset`: a sentence for the operator.
fn second_factor<E: Environment + ?Sized>(
    env: &E,
    login: &str,
    action: SecondFactorAction,
) -> Result<String, String> {
    let config = config::from_env(env).map_err(|errors| errors.to_string())?;
    let login =
        Login::parse(login).map_err(|error| format!("{login:?} is not a login name: {error}"))?;
    let path = config.database_path();
    let db = Database::open(&path)
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    db.check_schema()
        .map_err(|error| format!("the database is not ready (start the app once): {error}"))?;
    let user = db
        .user_by_login(&login)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("no account is named {:?}", login.as_str()))?;
    match action {
        SecondFactorAction::Status => {
            let status = db
                .second_factor_status(user.id, SystemClock.now_millis())
                .map_err(|error| error.to_string())?;
            let totp = match status.totp {
                TotpState::Off => "off",
                TotpState::Pending => {
                    "pending (no code confirmed it yet, so logging in does not ask for one)"
                }
                TotpState::Active => "active",
            };
            let wrong = wrong_codes_line(
                status.failed_attempts,
                status.last_failed_at,
                SystemClock.now_millis(),
            );
            let window = db
                .wrong_codes_in_window(user.id, SystemClock.now_millis())
                .map_err(|error| error.to_string())?;
            Ok(format!(
                "authenticator: {totp}\npasskeys: {}\nrecovery codes left: {}\n{wrong}{}{}",
                status.passkeys,
                status.recovery_codes_remaining,
                window_line(window).map_or_else(String::new, |line| format!("\n{line}")),
                required_line(&status, SystemClock.now_millis())
                    .map_or_else(String::new, |line| format!("\n{line}"))
            ))
        }
        SecondFactorAction::Reset => {
            let removed = db
                .reset_second_factor(user.id, SystemClock.now_millis())
                .map_err(|error| error.to_string())?;
            if removed {
                Ok(format!(
                    "the second factor of {:?} is off, its passkeys are removed and every session of the account has ended; the person logs in with the password (reset-link makes a new one) and can enrol again; where the settings ask for a second factor, its time for that goes on with the rest (user get), and user release gives it the whole time\nits API tokens and its links to a sign-in provider stay: if somebody else had the account, look at them too (token list {}, identity list {})",
                    login.as_str(),
                    login.as_str(),
                    login.as_str()
                ))
            } else {
                Err(format!(
                    "{:?} has no authenticator and no passkey, nothing was changed",
                    login.as_str()
                ))
            }
        }
    }
}

/// The line of `2fa-status` at `now` for an account that the settings ask a second factor of (ADR 0077), with the time it has for it
/// (ADR 0080).
fn required_line(status: &SecondFactorStatus, now: i64) -> Option<String> {
    let until = status.set_up_until.filter(|_until| status.required)?;
    if status.totp == TotpState::Active || status.passkeys > 0 {
        return Some(
            "this instance asks a second factor of the account (settings get second-factor)"
                .to_owned(),
        );
    }
    if status.locked {
        return Some(
            "this instance asks a second factor of the account, it has none, and its time to set one up is over: it is locked, can only log out, and its API tokens do nothing; user release gives it the whole time again (settings get second-factor)"
                .to_owned(),
        );
    }
    let time = if until <= now {
        "its time for that is over, and it is not locked only because no other admin could release it: user release gives it the whole time again".to_owned()
    } else {
        format!(
            "it has time until {}, then it is locked: user release gives it the whole time again",
            crate::resource::rfc3339(until).unwrap_or_default()
        )
    };
    Some(format!(
        "this instance asks a second factor of the account, and it has none: after the login it can only set one up, log out or delete itself, and its API tokens do nothing (settings get second-factor)\n{time}"
    ))
}

/// The line of `2fa-status` about wrong codes in a row: the count and what it means now (ADR 0020
/// addendum): open, paused for some more seconds, or locked.
fn wrong_codes_line(failed: u32, last_failed_at: Option<i64>, now: i64) -> String {
    let state = match standing(failed, last_failed_at.unwrap_or(0), now) {
        Standing::Open => "the authenticator app is checked".to_owned(),
        Standing::Paused { wait_ms } => format!(
            "the authenticator app is paused for {} more seconds; a recovery code still works",
            u64::try_from(wait_ms).unwrap_or(0).div_ceil(1000)
        ),
        Standing::Locked => "the authenticator app is locked; a recovery code unlocks it, or reset the second factor with 2fa-reset".to_owned(),
    };
    format!("wrong codes in a row: {failed} ({state})")
}

/// The line of `2fa-status` about the rolling window of wrong codes of the authenticator app (ADR
/// 0020 addendum, #289): there is none while the window is empty; otherwise how many of the cap
/// lie in the last 24 hours and, at the cap, how long no code is checked.
fn window_line(window: Window) -> Option<String> {
    if window.count == 0 {
        return None;
    }
    let state = match window.wait_ms {
        None => "the authenticator app is checked".to_owned(),
        Some(wait_ms) => format!(
            "no code is checked for {} more seconds; a recovery code still works",
            u64::try_from(wait_ms).unwrap_or(0).div_ceil(1000)
        ),
    };
    Some(format!(
        "wrong codes of the authenticator app in the last 24 hours: {} of {CAP_WRONG_CODES} ({state})",
        window.count
    ))
}

/// Builds password hashing from the configuration: reads the offline list and makes the dummy
/// hash (whose duration is logged as the calibration of the Argon2 parameters).
///
/// # Errors
///
/// A sentence for the operator.
pub fn passwords(config: &Config) -> Result<Passwords, String> {
    let settings = &config.accounts;
    let blocklist = match &settings.blocklist {
        None => Blocklist::default(),
        Some(path) => Blocklist::from_text(&std::fs::read_to_string(path).map_err(|error| {
            format!(
                "cannot read STUFFCLOUD_PASSWORD_BLOCKLIST_FILE {}: {}",
                path.display(),
                error.kind()
            )
        })?),
    };
    let concurrency = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let passwords = Passwords::new(settings.argon2, settings.policy, blocklist, concurrency)
        .map_err(|error| format!("invalid Argon2 parameters: {error}"))?
        .for_host(config.app_url.origin().host());
    tracing::info!(
        target: "stuffcloud::server",
        memory_kib = settings.argon2.memory_kib,
        iterations = settings.argon2.iterations,
        parallelism = settings.argon2.parallelism,
        hash_ms = u64::try_from(passwords.calibration_ms()).unwrap_or(u64::MAX),
        concurrency = passwords.concurrency(),
        easy_passwords = "refused",
        breached_list = passwords_listed(settings.blocklist.is_some()),
        "password hashing ready (one Argon2id hash took hash_ms; keep it well below a second)"
    );
    Ok(passwords)
}

fn passwords_listed(configured: bool) -> &'static str {
    if configured { "configured" } else { "none" }
}

/// The hash of the first admin's password. Whether it is easy to guess or on the list of the operator counts only while the
/// account is still `to_come`: later the variables are ignored, and an instance must go on starting with a new version.
fn bootstrap_admin_hash(
    config: &Config,
    passwords: &Passwords,
    to_come: bool,
) -> Result<Option<String>, String> {
    let Some(admin) = &config.accounts.bootstrap_admin else {
        return Ok(None);
    };
    let password = admin.password.expose();
    let context = PasswordContext {
        login: admin.login.as_str(),
        email: admin
            .email
            .as_ref()
            .map(stuffcloud_core::account::Email::as_str),
    };
    let breached = to_come && passwords.breached(password);
    let problems = passwords.policy().check(password, &context, breached);
    let easy = || {
        let names = [context.login, context.email.unwrap_or_default()];
        (to_come && passwords.easy_now(password, &names)).then_some(PasswordProblem::Easy)
    };
    if let Some(problem) = problems.first().copied().or_else(easy) {
        return Err(format!("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: {problem}"));
    }
    passwords.hash_now(password).map(Some)
}

/// Writes one line; a closed stdout or stderr is not worth a panic.
fn report(stream: &mut dyn Write, line: &str) {
    let _ignored = writeln!(stream, "{line}");
}

fn usage(err: &mut dyn Write) -> u8 {
    report(err, USAGE);
    EXIT_USAGE
}

fn print_openapi(out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match openapi::to_json() {
        Ok(json) => {
            let _ignored = out.write_all(json.as_bytes());
            EXIT_OK
        }
        Err(error) => {
            report(err, &format!("cannot render the OpenAPI document: {error}"));
            EXIT_FAILURE
        }
    }
}

fn print_permissions(out: &mut dyn Write) -> u8 {
    let _ignored = out.write_all(permissions_document().as_bytes());
    EXIT_OK
}

/// The text of `docs/api/permissions.md`: the matrix and the route table of this build.
#[must_use]
pub fn permissions_document() -> String {
    permissions_markdown(&server::declared_routes())
}

/// The address the health check connects to: the listen address, with an unspecified IP
/// (`0.0.0.0`, `::`) replaced by the loopback address of the same family.
#[must_use]
pub fn probe_address(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        other => other,
    };
    SocketAddr::new(ip, listen.port())
}

/// Asks `GET /readyz` on `address`; `true` for a 200 answer.
#[must_use]
pub fn probe(address: SocketAddr) -> bool {
    ask_ready(address).unwrap_or(false)
}

/// The probe itself; any I/O problem means "not ready".
fn ask_ready(address: SocketAddr) -> std::io::Result<bool> {
    let mut stream = TcpStream::connect_timeout(&address, HEALTHCHECK_TIMEOUT)?;
    stream.set_read_timeout(Some(HEALTHCHECK_TIMEOUT))?;
    stream.set_write_timeout(Some(HEALTHCHECK_TIMEOUT))?;
    stream.write_all(b"GET /readyz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut status_line = [0_u8; 12];
    stream.read_exact(&mut status_line)?;
    Ok(&status_line == b"HTTP/1.1 200")
}

fn healthcheck<E: Environment + ?Sized>(env: &E, err: &mut dyn Write) -> u8 {
    let Some(listen) = config::listen_from(env) else {
        report(err, "healthcheck: STUFFCLOUD_LISTEN is not a valid address");
        return EXIT_FAILURE;
    };
    if probe(probe_address(listen)) {
        EXIT_OK
    } else {
        report(err, "healthcheck: the API is not ready");
        EXIT_FAILURE
    }
}

/// Logs a warning for every database file that group or others can read (the database holds
/// password hashes and, without a secrets key, the TOTP secrets in plain text). `Database::open`
/// makes the files owner-only itself, so a file reported here is one whose mode could not be changed: a
/// file of another owner, or a mount without Unix modes. Returns how many files were reported.
fn warn_about_exposed_files(path: &Path) -> usize {
    let exposed = exposed_files(path);
    for file in &exposed {
        tracing::warn!(
            target: "stuffcloud::server",
            file = %file.path.display(),
            mode = format!("{:04o}", file.mode),
            "database file is readable by group or others; it holds password hashes and TOTP secrets: make it owner-only (chmod 600) or fix the mount (docs/SPEC.md section 11)"
        );
    }
    exposed.len()
}

/// Logs a warning when group or others can access the file with the secret of the bootstrap token,
/// before and after the first start: the secret is that of a live admin token (#300). Returns
/// whether it did. A missing file, and a platform without permission bits, give none.
fn warn_about_exposed_token_file(path: Option<&Path>) -> bool {
    let Some(file) = path.and_then(exposed_file) else {
        return false;
    };
    tracing::warn!(
        target: "stuffcloud::server",
        file = %file.path.display(),
        mode = format!("{:04o}", file.mode),
        "the file of STUFFCLOUD_BOOTSTRAP_TOKEN_FILE is accessible to group or others; it holds the secret of an admin token: make it readable only for the user the app runs as (chmod 600), and remove it after the first start"
    );
    true
}

/// Logs a warning when group or others can access the file with the secrets keys: whoever has it and
/// a copy of the database can read every stored secret. Returns whether it did.
fn warn_about_exposed_key_file<E: Environment + ?Sized>(env: &E) -> bool {
    let Some(file) = env
        .var(KEY_FILE_VARIABLE)
        .and_then(|path| exposed_file(Path::new(&path)))
    else {
        return false;
    };
    tracing::warn!(
        target: "stuffcloud::secrets",
        file = %file.path.display(),
        mode = format!("{:04o}", file.mode),
        "the file of STUFFCLOUD_SECRETS_KEY_FILE is accessible to group or others; it opens every stored secret: make it readable only for the user the app runs as (chmod 600)"
    );
    true
}

/// The keys of the write-only secrets, with what is wrong with them and the stored secrets in the
/// log. TOTP secrets that are still in plain text are encrypted first when there is a key. No state of
/// the keys or of a secret stops the start: what needs an unavailable one is off until it is fixed.
///
/// # Errors
///
/// Only when the database fails: a sentence for the operator, and the app does not start.
fn load_vault<E: Environment + ?Sized>(env: &E, db: &Database) -> Result<Vault, String> {
    let vault = Vault::from_env(env);
    let _exposed = warn_about_exposed_key_file(env);
    let _encrypted = protect_totp(db, &vault, &operator_context(false))
        .map_err(|error| format!("cannot encrypt the TOTP secrets: {error}"))?;
    let stored =
        Stored::read(db).map_err(|error| format!("cannot read the stored secrets: {error}"))?;
    let _lines = log_problems(&vault, &stored);
    Ok(vault)
}

/// What the log says when [`revoke_documented_secret`] found one.
const EXAMPLE_SECRET_REVOKED: &str = "an API token had the example secret of the documentation, which everybody can read; it was revoked together with the tokens and invitations it made. Check the audit log for writes of this token, then make a new one on the host (an admin scope needs --expires): stuffcloud-app token put <account> <name> --scope <scope> --expires <YYYY-MM-DDTHH:MM:SSZ>";

/// Revokes the token whose secret is the example of the API documentation (#337): releases before
/// #300 accepted it as the bootstrap token, so an instance may have an admin token that everybody
/// knows. It is revoked and not a reason to refuse the start: the instance is safe at once, and the
/// operator goes on with a new token from the host's command line. Returns whether there was one.
/// The token can only be that of a service account, so its login name may stand in the log.
fn revoke_documented_secret(db: &Database, now: i64) -> Result<bool, DbError> {
    let hash = issued(&ApiSecret::documented_example()).hash;
    let Some((token, cascaded)) = db.revoke_known_secret(&hash, now)? else {
        return Ok(false);
    };
    tracing::error!(
        target: "stuffcloud::server",
        token_id = token.id,
        account = %token.owner.login,
        name = %token.name,
        cascaded,
        "{EXAMPLE_SECRET_REVOKED}"
    );
    Ok(true)
}

fn serve<E: Environment + ?Sized>(env: &E, err: &mut dyn Write) -> u8 {
    let config = match config::from_env(env) {
        Ok(config) => config,
        Err(errors) => {
            report(err, &errors.to_string());
            return EXIT_FAILURE;
        }
    };
    telemetry::init(config.log_level, config.log_format);
    match start(&config) {
        Ok(()) => EXIT_OK,
        Err(message) => {
            tracing::error!(target: "stuffcloud::server", error = %message, "stopped");
            report(err, &message);
            EXIT_FAILURE
        }
    }
}

/// Starts what the app does by itself besides sending mail.
fn spawn_keepers(state: &AppState) -> [Option<JoinHandle<()>>; 5] {
    [
        Some(spawn_purger(state.clone(), PURGE_INTERVAL)),
        spawn_keeper(state.clone(), TICK, CHECK_EVERY),
        Some(spawn_time_keeper(state.clone(), site_work::INTERVAL)),
        spawn_store_keeper(state.clone(), site_work::INTERVAL),
        Some(spawn_report_keeper(state.clone(), TAKE_EVERY)),
    ]
}

/// Hosting as the configuration has it. The log says what the running app does, not what the variable says.
fn configured_hosting(config: &Config) -> Hosting {
    let hosting = Hosting::new(config.sites_dir.clone()).with_reserve(config.sites_reserve_bytes);
    if hosting.is_configured() {
        tracing::info!(target: "stuffcloud::server", reserve_bytes = hosting.reserve_bytes(), "hosting is on; uploads leave this much of the disk free (0: nobody looks)");
    }
    hosting
}

/// The same state with the directories of the sites.
fn with_sites(state: AppState, config: &Config, site_routes: Arc<SiteRoutes>) -> AppState {
    let reports = ReportFiles::new(config.edge_reports_dir.clone());
    state
        .with_site_routes(site_routes)
        .with_hosting(Arc::new(configured_hosting(config)))
        .with_report_files(Arc::new(reports))
}

/// Answers requests until SIGTERM or Ctrl+C.
async fn answer_requests(listener: TcpListener, state: AppState) {
    let connections = Connections::new(ConnectionLimits::default(), state.metrics());
    let stop = server::shutdown_signal();
    connections::serve(listener, server::router(state), connections, stop).await;
}

/// What the app writes down once it listens and before its first answer.
async fn note_start(state: &AppState) -> Result<(), String> {
    let app_host = state.auth().app_origin.host().to_owned();
    let now = state.now_millis();
    state
        .db(move |db| db.hold_app_address(&app_host, now))
        .await
        .map_err(|_logged| "cannot note the address of the app".to_owned())?;
    // A login from a clock that was ahead must not count because its time came.
    forget_future_logins(state).await;
    Ok(())
}

/// Opens and migrates the database, runs the bootstrap, then serves until SIGTERM or
/// Ctrl+C.
///
/// # Errors
///
/// A sentence for the operator.
pub fn start(config: &Config) -> Result<(), String> {
    let path = config.database_path();
    let db = Database::open(&path)
        .map_err(|error| format!("cannot open the database {}: {error}", path.display()))?;
    let report = db
        .migrate()
        .map_err(|error| format!("cannot migrate the database: {error}"))?;
    let _reported = warn_about_exposed_files(&path);
    let _exposed = warn_about_exposed_token_file(config.bootstrap_token_file.as_deref());
    tracing::info!(
        target: "stuffcloud::server",
        schema_version = report.version,
        applied = ?report.applied,
        "database ready"
    );
    let clock = SystemClock;
    let _revoked = revoke_documented_secret(&db, clock.now_millis())
        .map_err(|error| format!("cannot revoke the example token: {error}"))?;
    let passwords = passwords(config)?;
    let to_come = db
        .awaits_bootstrap()
        .map_err(|error| format!("cannot read the database: {error}"))?;
    let admin_hash = bootstrap_admin_hash(config, &passwords, to_come)?;
    let admin = match (&config.accounts.bootstrap_admin, &admin_hash) {
        (Some(admin), Some(hash)) => Some(NewAccount {
            login: &admin.login,
            email: admin.email.as_ref(),
            role: Role::Admin,
            password_hash: hash,
        }),
        _ => None,
    };
    let _bootstrap = bootstrap::run_with(
        &db,
        config.bootstrap_config.as_deref(),
        admin.as_ref(),
        config.bootstrap_token.as_ref(),
        config.bootstrap_token_problem.as_ref(),
        clock.now_millis(),
    )
    .map_err(|error| error.to_string())?;
    check_app_address(&db, config.app_url.origin().host())?;
    let _lines = report_site_settings(&db);
    let purged = db
        .purge_expired_sessions(&config.session, clock.now_millis())
        .map_err(|error| format!("cannot purge expired sessions: {error}"))?;
    tracing::info!(target: "stuffcloud::server", purged, "expired sessions purged");
    // A route without a declared policy never serves a request: the start fails instead.
    verify(&server::declared_routes(), &openapi::document()).map_err(|error| error.to_string())?;
    // The queue of the optional mailer; its worker starts with the server and sends only while the
    // settings group `smtp` exists.
    let (mailer, mail_worker) = Mailer::queue(QUEUE_CAPACITY);
    let vault = load_vault(&ProcessEnvironment, &db)?;
    let site_routes = start_routes(config, &db, clock.now_millis());
    let state = AppState::new(
        Arc::new(db),
        Arc::new(MatrixPolicy),
        Arc::new(clock),
        config.limits,
        AuthSettings {
            app_origin: config.app_url.origin().clone(),
            timeouts: config.session,
            max_sessions: config.accounts.max_sessions,
        },
        Accounts::new(passwords, config.accounts.trusted_proxies.clone()),
        mailer,
    )
    .with_vault(vault)
    .with_audit_retention(config.audit_retention_days);
    let state = with_sites(state, config, site_routes);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the runtime: {error}"))?;
    let listen = config.listen;
    runtime.block_on(async move {
        // The log names the address the socket has: with port 0 the system chose the port.
        let (listener, address) = TcpListener::bind(listen)
            .await
            .and_then(|listener| {
                let address = listener.local_addr()?;
                Ok((listener, address))
            })
            .map_err(|error| format!("cannot listen on {listen}: {error}"))?;
        // Only now: a start that fails, for example with a mistyped address, must not hold that address (#477).
        note_start(&state).await?;
        tracing::info!(target: "stuffcloud::server", listen = %address, "listening");
        // One of them opens the storage of the sites, which can take long; only what needs it waits for that.
        let _keepers = spawn_keepers(&state);
        let _mailer = mail_worker.spawn(
            state.clone(),
            Delivery::new(
                Arc::new(SmtpTransport::default()),
                Arc::new(ProcessEnvironment),
            ),
        );
        answer_requests(listener, state).await;
        Ok::<_, String>(())
    })?;
    tracing::info!(target: "stuffcloud::server", "stopped cleanly");
    Ok(())
}

#[path = "cli_passkeys.rs"]
mod passkey_commands;

#[cfg(test)]
#[path = "cli_passkeys_tests.rs"]
mod passkey_tests;

#[cfg(test)]
#[path = "cli_token_tests.rs"]
mod token_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MapEnvironment;

    fn call(args: &[&str], env: &MapEnvironment) -> (u8, String, String) {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(&args, env, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    /// The error `start` refuses with. A start that does not refuse would serve until the
    /// process ends; the thread and the time limit turn that into a failed test (and a
    /// caught mutant) instead of a hung test run.
    fn refusal(config: &Config) -> String {
        let (sender, receiver) = std::sync::mpsc::channel();
        let config = config.clone();
        let _detached = std::thread::spawn(move || {
            let _sent = sender.send(start(&config));
        });
        match receiver.recv_timeout(Duration::from_secs(10)) {
            Ok(Err(error)) => error,
            Ok(Ok(())) => panic!("the app started and stopped instead of refusing"),
            Err(error) => panic!("the app did not refuse to start: {error}"),
        }
    }

    /// ADR 0050: an app that refuses to start could take no site down.
    #[test]
    fn a_missing_directory_for_the_routes_is_no_reason_to_refuse_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let db = Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
            .with("STUFFCLOUD_DATA_DIR", data.to_str().unwrap());
        assert!(!start_routes(&config::from_env(&env).unwrap(), &db, 1).enabled());
        assert!(!warn_about_zones_without_routes(&db));
        crate::stranded::tests::with_a_site(&db);
        assert!(warn_about_zones_without_routes(&db));
        let missing = dir.path().join("missing");
        let env = env.with("STUFFCLOUD_ROUTES_DIR", missing.to_str().unwrap());
        let routes = start_routes(&config::from_env(&env).unwrap(), &db, 1);
        assert!(routes.enabled() && routes.standing().is_unsafe());
        assert!(!missing.exists(), "a mount that is missing is not made up");
    }

    /// #525: nothing that is over is served again by a start, not even until the first pass.
    #[test]
    fn a_start_looks_first_at_who_may_still_host() {
        const NOW: i64 = 1_800_000_000_000;
        const PERIOD: i64 = 604_800_000;
        let dir = tempfile::tempdir().unwrap();
        let [data, served] = ["data", "served"].map(|name| {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).unwrap();
            path
        });
        let db = Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        crate::stranded::tests::with_a_published_site(&db);
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
            .with("STUFFCLOUD_DATA_DIR", data.to_str().unwrap())
            .with("STUFFCLOUD_ROUTES_DIR", served.to_str().unwrap());
        let config = config::from_env(&env).unwrap();
        let routes = |now| {
            let _routes = start_routes(&config, &db, now);
            let serving = db.serving().unwrap().routes;
            let should: Vec<String> = serving.into_values().flatten().collect();
            let is = std::fs::read_dir(served.join("example.org"))
                .map_or(0, |files| files.flatten().count());
            assert_eq!(is, should.len());
            should
                .iter()
                .filter(|file| file.starts_with("garden"))
                .count()
        };
        assert_eq!(routes(NOW), 1);
        let ctx = WriteContext {
            now: NOW,
            actor: None,
            dry_run: false,
        };
        let staff = stuffcloud_core::zone::Zone {
            hosting_roles: vec![Role::Admin],
            ..stuffcloud_core::zone::Zone::default()
        };
        let zone = stuffcloud_core::zone::Domain::parse("example.org").unwrap();
        let none = Preconditions::default();
        let _written = db.put_zone(&zone, &staff, None, &none, &ctx).unwrap();
        assert_eq!(routes(NOW + PERIOD - 1), 1);
        // Not even when the end cannot be written.
        let other = rusqlite::Connection::open(config.database_path()).unwrap();
        let full = "CREATE TRIGGER full BEFORE UPDATE ON hosting_periods BEGIN SELECT RAISE(ABORT, 'full'); END";
        other.execute_batch(full).unwrap();
        assert_eq!(routes(NOW + PERIOD), 0);
        assert_eq!(routes(NOW + PERIOD - 1), 1);
        other.execute_batch("DROP TRIGGER full").unwrap();
        assert_eq!(routes(NOW + PERIOD), 0);
    }

    #[cfg(unix)]
    #[test]
    fn an_edge_without_a_group_of_its_own_is_worth_a_warning() {
        assert!(!warn_about_group_of_edge(None));
        let dir = tempfile::tempdir().unwrap();
        assert!(warn_about_group_of_edge(Some(dir.path())));
        // It belongs to root.
        assert!(!warn_about_group_of_edge(Some(Path::new("/"))));
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_for_edge_that_others_may_write_is_worth_a_warning() {
        use std::os::unix::fs::PermissionsExt as _;
        assert!(!warn_about_writers_for_edge(None));
        let dir = tempfile::tempdir().unwrap();
        for (mode, warns) in [(0o755, false), (0o750, false), (0o770, true), (0o702, true)] {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(
                warn_about_writers_for_edge(Some(dir.path())),
                warns,
                "{mode:o}"
            );
        }
    }

    /// #492: a command that knows no directory of the routes says that it changed the database only, and nothing else
    /// does. It is no failure: an instance may serve no sites.
    #[test]
    fn a_command_without_a_directory_for_the_routes_warns() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://stuff.example.org")
            .with("STUFFCLOUD_DATA_DIR", data.to_str().unwrap());
        let db = Database::open(&data.join("stuffcloud.sqlite3")).unwrap();
        let _ = db.migrate().unwrap();
        let _ = db.bootstrap(&[], None, 1000).unwrap();
        crate::stranded::tests::with_a_site(&db);
        let said = |env: &MapEnvironment, args: &[&str]| {
            let (code, _, err) = call(args, env);
            assert_eq!(code, EXIT_OK, "{args:?}: {err}");
            err
        };
        let warning = format!("{ROUTES_NOT_CHANGED}\n");
        let disable = ["user", "put", "alice", "user", "disabled"];
        // The second time nothing changes, and the web server is still not told.
        assert_eq!(said(&env, &disable), warning);
        assert_eq!(said(&env, &disable), warning);
        for quiet in [
            &["user", "put", "alice", "user", "active", "--dry-run"][..],
            &["user", "get", "alice"],
            &["zone", "list"],
            &["service-account", "put", "robot", "user"],
        ] {
            assert_eq!(said(&env, quiet), "", "{quiet:?}");
        }
        let (code, _, err) = call(&["zone", "delete", "example.net"], &env);
        assert_eq!(code, EXIT_FAILURE);
        assert!(!err.contains(&warning), "{err}");
        let routes = dir.path().join("routes");
        std::fs::create_dir(&routes).unwrap();
        let env = env.with("STUFFCLOUD_ROUTES_DIR", routes.to_str().unwrap());
        assert_eq!(said(&env, &disable), "");
    }

    #[test]
    fn usage_errors() {
        for args in [vec!["nope"], vec!["serve", "extra"], vec!["openapi", "x"]] {
            let (code, out, err) = call(&args, &MapEnvironment::default());
            assert_eq!(code, EXIT_USAGE, "{args:?}");
            assert_eq!(out, "");
            assert_eq!(err.trim_end(), USAGE);
        }
    }

    #[test]
    fn help_and_version() {
        for flag in ["help", "--help", "-h"] {
            let (code, out, _) = call(&[flag], &MapEnvironment::default());
            assert_eq!((code, out.trim_end()), (EXIT_OK, USAGE));
        }
        for flag in ["version", "--version"] {
            let (code, out, _) = call(&[flag], &MapEnvironment::default());
            assert_eq!(code, EXIT_OK);
            assert_eq!(
                out,
                format!("stuffcloud-app {}\n", env!("CARGO_PKG_VERSION"))
            );
        }
    }

    #[test]
    fn openapi_prints_the_document() {
        let (code, out, err) = call(&["openapi"], &MapEnvironment::default());
        assert_eq!(code, EXIT_OK);
        assert_eq!(err, "");
        assert_eq!(out, openapi::to_json().unwrap());
    }

    /// The main thread of a program has 1 MiB of stack with the Windows linker, an eighth of what Linux gives
    /// it, and every new route makes the document bigger (#427).
    #[test]
    fn the_documents_fit_into_the_smallest_main_stack() {
        for command in ["openapi", "permissions"] {
            let printed = std::thread::Builder::new()
                .stack_size(1 << 20)
                .spawn(move || call(&[command], &MapEnvironment::default()))
                .unwrap();
            let (code, out, _err) = printed.join().unwrap();
            assert_eq!(code, EXIT_OK, "{command}");
            assert!(out.ends_with('\n'), "{command}");
        }
    }

    #[test]
    fn caddyfile_prints_the_committed_file() {
        let (code, out, err) = call(&["caddyfile"], &MapEnvironment::default());
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));
        assert_eq!(out, include_str!("../../../docker/caddy/serving.caddy"));
    }

    #[test]
    fn permissions_prints_the_matrix_and_the_routes() {
        let (code, out, err) = call(&["permissions"], &MapEnvironment::default());
        assert_eq!(code, EXIT_OK);
        assert_eq!(err, "");
        assert_eq!(out, permissions_document());
        assert!(out.starts_with(
            "# Permissions
"
        ));
        assert!(
            out.contains("| PUT | `/api/v1/settings/reserved-names` | `admin:settings:write` |")
        );
        assert!(out.contains("| GET | `/healthz` | public |"));
    }

    #[test]
    fn serve_reports_every_configuration_problem() {
        for args in [vec![], vec!["serve"]] {
            let (code, _, err) = call(&args, &MapEnvironment::default());
            assert_eq!(code, EXIT_FAILURE);
            assert!(err.starts_with("invalid configuration:"), "{err}");
            assert!(err.contains("STUFFCLOUD_APP_URL: is required"), "{err}");
            assert!(err.contains("STUFFCLOUD_DATA_DIR: is required"), "{err}");
        }
    }

    /// An instance that was bootstrapped with the example secret, before that was refused.
    fn bootstrapped_with_the_example(path: &Path) -> Database {
        let db = Database::open(path).unwrap();
        let _ = db.migrate().unwrap();
        let token = config::BootstrapToken {
            login: Login::parse("automation").unwrap(),
            scopes: stuffcloud_core::scope::Scopes::parse(["admin:users:write"]).unwrap(),
            days: 30,
            secret: ApiSecret::documented_example(),
        };
        let now = SystemClock.now_millis();
        let _ = bootstrap::run_with(&db, None, None, Some(&token), None, now).unwrap();
        db
    }

    fn example_is_live(db: &Database) -> bool {
        let hash = issued(&ApiSecret::documented_example()).hash;
        db.live_token_hashes(SystemClock.now_millis())
            .unwrap()
            .contains(&hash)
    }

    #[test]
    fn the_example_secret_is_revoked_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = bootstrapped_with_the_example(&dir.path().join("s.sqlite3"));
        assert!(example_is_live(&db));
        let now = SystemClock.now_millis();
        assert!(revoke_documented_secret(&db, now).unwrap());
        assert!(!example_is_live(&db));
        assert!(!revoke_documented_secret(&db, now).unwrap());
        // The way back: the account is still there, and the command line makes it a new token.
        let login = Login::parse("automation").unwrap();
        assert!(db.service_account(&login).unwrap().is_some());
    }

    /// A new app address that a site already has.
    #[test]
    fn serve_refuses_the_address_of_a_site() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = config::from_env(
            &MapEnvironment::default()
                .with("STUFFCLOUD_APP_URL", "https://garden.example.org")
                .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap()),
        )
        .unwrap();
        config.listen = "127.0.0.1:0".parse().unwrap();
        let db = Database::open(&config.database_path()).unwrap();
        let _ = db.migrate().unwrap();
        crate::stranded::tests::with_a_site(&db);
        assert!(
            refusal(&config)
                .starts_with("STUFFCLOUD_APP_URL: the host garden.example.org belongs to a site;")
        );
    }

    /// The start itself revokes it, before anybody can connect, and a token file that was emptied
    /// since the first start does not stop it. The taken port ends the start after both.
    #[test]
    fn a_later_start_revokes_the_example_and_goes_on_with_an_emptied_token_file() {
        let dir = tempfile::tempdir().unwrap();
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://app.example.com")
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap())
            .with(
                "STUFFCLOUD_LISTEN",
                &taken.local_addr().unwrap().to_string(),
            )
            .with("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE", "/run/secrets/token")
            .with_file("/run/secrets/token", "");
        let config = config::from_env(&env).unwrap();
        let first = start(&config).unwrap_err();
        assert!(
            first.contains("STUFFCLOUD_BOOTSTRAP_TOKEN_FILE: the file it names is empty"),
            "{first}"
        );
        let db = bootstrapped_with_the_example(&config.database_path());
        let later = start(&config).unwrap_err();
        assert!(later.starts_with("cannot listen on "), "{later}");
        assert!(!example_is_live(&db));
    }

    #[test]
    fn no_token_file_gives_no_warning() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!warn_about_exposed_token_file(None));
        let missing = dir.path().join("missing");
        assert!(!warn_about_exposed_token_file(Some(&missing)));
    }

    #[cfg(unix)]
    #[test]
    fn a_token_file_that_others_can_read_gives_a_warning() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, b"").unwrap();
        for (mode, warned) in [
            (0o600, false),
            (0o400, false),
            (0o640, true),
            (0o604, true),
            (0o644, true),
        ] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(
                warn_about_exposed_token_file(Some(&path)),
                warned,
                "{mode:o}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn exposed_database_files_are_counted_for_the_warning() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.sqlite3");
        assert_eq!(
            warn_about_exposed_files(&path),
            0,
            "no file, nothing to warn about"
        );
        std::fs::write(&path, b"").unwrap();
        let log = |mode: u32| {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            warn_about_exposed_files(&path)
        };
        assert_eq!(log(0o600), 0);
        assert_eq!(log(0o644), 1);
        assert_eq!(log(0o640), 1);
        assert_eq!(log(0o604), 1);
        let wal = dir.path().join("app.sqlite3-wal");
        std::fs::write(&wal, b"").unwrap();
        std::fs::set_permissions(&wal, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(log(0o644), 2);
        assert_eq!(log(0o600), 1, "the log file alone is still exposed");
    }

    #[test]
    fn probe_addresses() {
        let cases = [
            ("0.0.0.0:8000", "127.0.0.1:8000"),
            ("[::]:8000", "[::1]:8000"),
            ("192.0.2.5:80", "192.0.2.5:80"),
            ("[2001:db8::1]:80", "[2001:db8::1]:80"),
            ("127.0.0.1:9", "127.0.0.1:9"),
        ];
        for (listen, expected) in cases {
            assert_eq!(
                probe_address(listen.parse().unwrap()),
                expected.parse::<SocketAddr>().unwrap()
            );
        }
    }

    /// Answers one connection with `answer` and returns the address.
    fn one_shot_server(answer: &'static [u8]) -> SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let _thread = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0_u8; 256];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(answer);
            }
        });
        address
    }

    #[test]
    fn probe_needs_a_200() {
        assert!(probe(one_shot_server(b"HTTP/1.1 200 OK\r\n\r\n")));
        assert!(!probe(one_shot_server(
            b"HTTP/1.1 503 Service Unavailable\r\n\r\n"
        )));
        assert!(!probe(one_shot_server(b"HTTP/1.1 20")));
        assert!(!probe(one_shot_server(b"")));
    }

    /// Both ends of a connection. The port of the first refuses connections: nothing listens on it,
    /// and no other test gets it while the connection is open. A port that was bound and released
    /// can be given to one.
    fn closed_port() -> (TcpStream, TcpStream) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (client, listener.accept().unwrap().0)
    }

    #[test]
    fn probe_of_a_closed_port_fails() {
        let (closed, _open) = closed_port();
        assert!(!probe(closed.local_addr().unwrap()));
    }

    #[test]
    fn healthcheck_command() {
        let address = one_shot_server(b"HTTP/1.1 200 OK\r\n\r\n");
        let env = MapEnvironment::default().with("STUFFCLOUD_LISTEN", &address.to_string());
        let (code, _, err) = call(&["healthcheck"], &env);
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));

        let (closed, _open) = closed_port();
        let address = closed.local_addr().unwrap();
        let env = MapEnvironment::default().with("STUFFCLOUD_LISTEN", &address.to_string());
        let (code, _, err) = call(&["healthcheck"], &env);
        assert_eq!(code, EXIT_FAILURE);
        assert_eq!(err.trim_end(), "healthcheck: the API is not ready");

        let env = MapEnvironment::default().with("STUFFCLOUD_LISTEN", "nonsense");
        let (code, _, err) = call(&["healthcheck"], &env);
        assert_eq!(code, EXIT_FAILURE);
        assert_eq!(
            err.trim_end(),
            "healthcheck: STUFFCLOUD_LISTEN is not a valid address"
        );
    }

    #[test]
    fn start_reports_database_and_bootstrap_problems() {
        let dir = tempfile::tempdir().unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "http://stuff.localhost")
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap())
            .with(
                "STUFFCLOUD_BOOTSTRAP_CONFIG",
                dir.path().join("missing.json").to_str().unwrap(),
            );
        let config = config::from_env(&env).unwrap();
        let error = refusal(&config);
        assert!(
            error.starts_with("cannot read the bootstrap configuration"),
            "{error}"
        );

        // A directory where the database file should be.
        let other = tempfile::tempdir().unwrap();
        let config = Config {
            data_dir: other.path().to_path_buf(),
            ..config
        };
        std::fs::create_dir(config.database_path()).unwrap();
        let error = refusal(&config);
        assert!(error.starts_with("cannot open the database"), "{error}");
    }

    #[test]
    fn start_refuses_a_weak_or_breached_admin_password_and_a_missing_list() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("breached.txt");
        std::fs::write(&list, "tomatoes in the rain\n").unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "http://stuff.localhost")
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap())
            .with("STUFFCLOUD_ARGON2_MEMORY_KIB", "7168")
            .with("STUFFCLOUD_ARGON2_ITERATIONS", "5")
            .with("STUFFCLOUD_PASSWORD_BLOCKLIST_FILE", list.to_str().unwrap())
            .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
            .with(
                "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD",
                "tomatoes in the rain",
            );
        let config = config::from_env(&env).unwrap();
        assert_eq!(
            refusal(&config),
            "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: this password is on the list of breached or common passwords; choose another"
        );
        // Nothing was created.
        let db = Database::open(&config.database_path()).unwrap();
        assert_eq!(db.bootstrapped_at().unwrap(), None);
        let missing = Config {
            accounts: config::AccountSettings {
                blocklist: Some(dir.path().join("nope.txt")),
                ..config.accounts.clone()
            },
            ..config
        };
        let error = refusal(&missing);
        assert!(
            error.starts_with("cannot read STUFFCLOUD_PASSWORD_BLOCKLIST_FILE "),
            "{error}"
        );
        assert_eq!(passwords_listed(true), "configured");
        assert_eq!(passwords_listed(false), "none");
    }

    /// The line of an account without wrong codes.
    const OPEN: &str = "wrong codes in a row: 0 (the authenticator app is checked)";

    /// An instance with nothing but the required settings and the variables of the first admin.
    fn with_first_admin(dir: &Path, password: &str) -> Config {
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "http://stuff.example.org")
            .with("STUFFCLOUD_DATA_DIR", dir.to_str().unwrap())
            .with("STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN", "root")
            .with("STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD", password);
        config::from_env(&env).unwrap()
    }

    /// #513: without a file of the operator, and before anything is created.
    #[test]
    fn the_first_admin_has_no_password_that_is_easy_to_guess() {
        let dir = tempfile::tempdir().unwrap();
        for easy in [
            "password1234",
            "stuff.example.org",
            "Stuffcloud-2026",
            "root12345678",
        ] {
            assert_eq!(
                refusal(&with_first_admin(dir.path(), easy)),
                format!(
                    "STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD: {}",
                    PasswordProblem::Easy
                ),
                "{easy}"
            );
        }
        let db = Database::open(&dir.path().join("stuffcloud.sqlite3")).unwrap();
        assert_eq!(db.bootstrapped_at().unwrap(), None);
    }

    /// The variables may stay when the account is there. An instance that was started with such a password starts after an
    /// update too.
    #[test]
    fn a_first_admin_that_exists_keeps_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let config = with_first_admin(dir.path(), "password1234");
        let passwords = passwords(&config).unwrap();
        assert!(bootstrap_admin_hash(&config, &passwords, true).is_err());
        let hash = bootstrap_admin_hash(&config, &passwords, false)
            .unwrap()
            .unwrap();
        assert!(hash.starts_with("$argon2id$"));
    }

    #[test]
    fn the_wrong_codes_line_says_what_the_count_means_now() {
        const LAST: i64 = 1_000_000_000_000;
        let checked = |failed: u32| {
            format!("wrong codes in a row: {failed} (the authenticator app is checked)")
        };
        assert_eq!(wrong_codes_line(0, None, LAST), checked(0));
        assert_eq!(wrong_codes_line(5, Some(LAST), LAST), checked(5));
        // The sixth wrong code starts a wait of a minute: the seconds left round up.
        let paused = |seconds: u32| {
            format!(
                "wrong codes in a row: 6 (the authenticator app is paused for {seconds} more seconds; a recovery code still works)"
            )
        };
        assert_eq!(wrong_codes_line(6, Some(LAST), LAST), paused(60));
        assert_eq!(wrong_codes_line(6, Some(LAST), LAST + 1), paused(60));
        assert_eq!(wrong_codes_line(6, Some(LAST), LAST + 59_000), paused(1));
        assert_eq!(wrong_codes_line(6, Some(LAST), LAST + 59_999), paused(1));
        assert_eq!(wrong_codes_line(6, Some(LAST), LAST + 60_000), checked(6));
        let locked = "wrong codes in a row: 20 (the authenticator app is locked; a recovery code unlocks it, or reset the second factor with 2fa-reset)";
        assert_eq!(wrong_codes_line(20, Some(LAST), LAST), locked);
        assert_eq!(
            wrong_codes_line(20, Some(LAST), LAST + 400 * 24 * 3_600_000),
            locked
        );
        // A count without a time (cannot be stored) is treated as long ago.
        assert_eq!(wrong_codes_line(3, None, LAST), checked(3));
    }

    #[test]
    fn the_window_line_is_there_only_when_wrong_codes_were_given() {
        let line = |count: usize, wait_ms: Option<i64>| window_line(Window { count, wait_ms });
        assert_eq!(line(0, None), None);
        assert_eq!(
            line(1, None).as_deref(),
            Some(
                "wrong codes of the authenticator app in the last 24 hours: 1 of 10 (the authenticator app is checked)"
            )
        );
        assert_eq!(
            line(9, None).as_deref(),
            Some(
                "wrong codes of the authenticator app in the last 24 hours: 9 of 10 (the authenticator app is checked)"
            )
        );
        // At the cap the seconds left round up, to the millisecond.
        let capped = |seconds: u64| {
            format!(
                "wrong codes of the authenticator app in the last 24 hours: 10 of 10 (no code is checked for {seconds} more seconds; a recovery code still works)"
            )
        };
        assert_eq!(line(10, Some(1)), Some(capped(1)));
        assert_eq!(line(10, Some(1000)), Some(capped(1)));
        assert_eq!(line(10, Some(1001)), Some(capped(2)));
        assert_eq!(line(10, Some(86_400_000)), Some(capped(86_400)));
        // A negative wait (cannot happen) shows as no seconds, not as an overflow.
        assert_eq!(line(10, Some(-5)), Some(capped(0)));
    }

    /// The second step of a login of `user_id` with the open challenge `challenge`.
    fn give_second_factor(
        db: &Database,
        user_id: i64,
        challenge: &stuffcloud_db::TokenHash,
        factor: &stuffcloud_core::second_factor::SecondFactor,
        at: i64,
    ) {
        let session = stuffcloud_db::NewSession {
            user_id,
            token_hash: *challenge,
            csrf_hash: *challenge,
            replaces: None,
            max_per_user: None,
        };
        let timeouts = stuffcloud_core::session::Timeouts::default();
        let _outcome = db
            .complete_second_step(challenge, factor, &session, &timeouts, at)
            .unwrap();
    }

    #[test]
    fn the_status_says_when_the_instance_asks_for_a_factor() {
        let status = |required, totp, passkeys| SecondFactorStatus {
            required,
            totp,
            passkeys,
            enabled_at: None,
            recovery_codes_remaining: 0,
            recovery_codes_generated_at: None,
            failed_attempts: 0,
            last_failed_at: None,
            set_up_until: Some(1_767_225_600_000),
            locked: false,
        };
        let line = |required, totp, passkeys| {
            required_line(&status(required, totp, passkeys), 1_767_225_599_999)
        };
        for (totp, passkeys) in [
            (TotpState::Off, 0),
            (TotpState::Active, 0),
            (TotpState::Off, 1),
        ] {
            assert_eq!(line(false, totp, passkeys), None);
        }
        let asks = Some(
            "this instance asks a second factor of the account (settings get second-factor)"
                .to_owned(),
        );
        assert_eq!(line(true, TotpState::Active, 0), asks);
        assert_eq!(line(true, TotpState::Off, 1), asks);
        assert_eq!(line(true, TotpState::Pending, 1), asks);
        for totp in [TotpState::Off, TotpState::Pending] {
            let missing = line(true, totp, 0).unwrap();
            assert!(missing.contains("and it has none: after the login it can only set one up"));
            assert!(missing.contains("\nit has time until 2026-01-01T00:00:00Z, then"));
        }
        let over = required_line(&status(true, TotpState::Off, 0), 1_767_225_600_000).unwrap();
        assert!(over.contains("\nits time for that is over, and it is not locked only because"));
        let locked = SecondFactorStatus {
            locked: true,
            ..status(true, TotpState::Off, 0)
        };
        let locked = required_line(&locked, 1_767_225_600_000).unwrap();
        assert!(locked.contains("it is locked, can only log out"));
        assert!(!locked.contains("delete itself"));
    }

    /// `2fa-status` after wrong codes in a row: a few are free, then the app is paused, then
    /// locked. Wrong recovery codes are always checked, so they are the way to raise the count.
    fn show_wrong_codes(db: &Database, user_id: i64, now: i64, env: &MapEnvironment) {
        use stuffcloud_core::recovery::{CODE_BYTES, RecoveryCode};
        use stuffcloud_core::second_factor::SecondFactor;
        use stuffcloud_core::token::Token;
        use stuffcloud_db::token_hash;
        let mut given = 0_u8;
        let mut wrong_until = |count: u8| {
            while given < count {
                given = given.checked_add(1).unwrap();
                let token = token_hash(&Token::from_bytes([given; 32]));
                let _id = db.create_challenge(user_id, &token, now).unwrap();
                let stranger = SecondFactor::Recovery(RecoveryCode::from_bytes([200; CODE_BYTES]));
                give_second_factor(db, user_id, &token, &stranger, now);
            }
            call(&["2fa-status", "alice"], env).1
        };
        assert!(
            wrong_until(3)
                .ends_with("wrong codes in a row: 3 (the authenticator app is checked)\n"),
            "free failures"
        );
        let paused = wrong_until(6);
        assert!(
            paused.contains("wrong codes in a row: 6 (the authenticator app is paused for ")
                && paused.contains(" more seconds; a recovery code still works)"),
            "{paused}"
        );
        assert!(
            wrong_until(20).ends_with("wrong codes in a row: 20 (the authenticator app is locked; a recovery code unlocks it, or reset the second factor with 2fa-reset)\n")
        );
    }

    /// `2fa-status` after wrong codes of the authenticator app: the rolling window of 24 hours
    /// shows only once there are any, and says when the cap is reached. The wrong codes are given
    /// two hours apart, ending two hours ago, so the waits of the count in a row never get in the
    /// way and the window of the real clock still holds all of them.
    fn show_window(db: &Database, env: &MapEnvironment) {
        use stuffcloud_core::second_factor::SecondFactor;
        use stuffcloud_core::token::Token;
        use stuffcloud_core::totp::{Secret, code_at, step_at};
        use stuffcloud_db::token_hash;
        const HOUR: i64 = 3_600_000;
        let carol = db
            .create_user(
                "carol",
                stuffcloud_core::session::UserKind::Person,
                Role::User,
                None,
                1,
            )
            .unwrap();
        let secret = Secret::from_bytes([6; 20]);
        let now = SystemClock.now_millis();
        let _ = db.begin_totp(carol.id, &secret, None, now).unwrap();
        let step = u64::try_from(step_at(now / 1000)).unwrap();
        let _ = db
            .confirm_totp(carol.id, &code_at(&secret, step), &[], None, None, now)
            .unwrap();
        // No wrong code: no line.
        let (_, out, _) = call(&["2fa-status", "carol"], env);
        assert!(!out.contains("in the last 24 hours"), "{out}");
        let wrong = SecondFactor::Totp(code_at(&secret, step.saturating_add(1000)));
        let mut given = 0_u8;
        let mut wrong_until = |count: u8| {
            while given < count {
                let at = now
                    .saturating_sub(20 * HOUR)
                    .saturating_add(i64::from(given).saturating_mul(2 * HOUR));
                let token = token_hash(&Token::from_bytes([given.saturating_add(100); 32]));
                let _id = db.create_challenge(carol.id, &token, at).unwrap();
                give_second_factor(db, carol.id, &token, &wrong, at);
                given = given.saturating_add(1);
            }
            call(&["2fa-status", "carol"], env).1
        };
        assert!(
            wrong_until(4).ends_with(
                "wrong codes of the authenticator app in the last 24 hours: 4 of 10 (the authenticator app is checked)\n"
            ),
            "below the cap"
        );
        let capped = wrong_until(10);
        assert!(
            capped.contains(
                "wrong codes of the authenticator app in the last 24 hours: 10 of 10 (no code is checked for "
            ) && capped.ends_with(" more seconds; a recovery code still works)\n"),
            "{capped}"
        );
    }

    #[test]
    fn the_second_factor_commands_show_and_reset_an_account() {
        use stuffcloud_core::recovery::{CODE_BYTES, COUNT, set_from};
        use stuffcloud_core::totp::{Secret, code_at, step_at};
        let dir = tempfile::tempdir().unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://app.example.com")
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
        // Before the first start the database is not ready.
        let (code, out, err) = call(&["2fa-status", "alice"], &env);
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
        assert!(
            err.starts_with("the database is not ready (start the app once): "),
            "{err}"
        );
        let config = config::from_env(&env).unwrap();
        let db = Database::open(&config.database_path()).unwrap();
        let _ = db.migrate().unwrap();
        let alice = db
            .create_user(
                "alice",
                stuffcloud_core::session::UserKind::Person,
                Role::User,
                None,
                1,
            )
            .unwrap();
        let (code, out, err) = call(&["2fa-status", "alice"], &env);
        assert_eq!(code, EXIT_OK, "{err}");
        assert_eq!(
            out.trim_end(),
            format!("authenticator: off\npasskeys: 0\nrecovery codes left: 0\n{OPEN}")
        );
        let (code, out, err) = call(&["2fa-reset", "alice"], &env);
        assert_eq!((code, out.as_str()), (EXIT_FAILURE, ""));
        assert_eq!(
            err.trim_end(),
            "\"alice\" has no authenticator and no passkey, nothing was changed"
        );
        // Enrol and confirm: the account has a second factor and ten codes.
        let secret = Secret::from_bytes([5; 20]);
        let now = SystemClock.now_millis();
        let _ = db.begin_totp(alice.id, &secret, None, now).unwrap();
        let (_, out, _) = call(&["2fa-status", "alice"], &env);
        assert!(out.starts_with("authenticator: pending ("), "{out}");
        let step = u64::try_from(step_at(now / 1000)).unwrap();
        let hashes: Vec<_> = set_from(&std::array::from_fn::<_, COUNT, _>(|index| {
            [u8::try_from(index).unwrap(); CODE_BYTES]
        }))
        .iter()
        .enumerate()
        .map(|(index, code)| {
            stuffcloud_db::recovery_entry(code, [u8::try_from(index).unwrap(); 16])
        })
        .collect();
        let _ = db
            .confirm_totp(alice.id, &code_at(&secret, step), &hashes, None, None, now)
            .unwrap();
        let (code, out, err) = call(&["2fa-status", "alice"], &env);
        assert_eq!(code, EXIT_OK, "{err}");
        assert_eq!(
            out.trim_end(),
            format!("authenticator: active\npasskeys: 0\nrecovery codes left: 10\n{OPEN}")
        );
        show_wrong_codes(&db, alice.id, now, &env);
        show_window(&db, &env);
        let (code, out, err) = call(&["2fa-reset", "alice"], &env);
        assert_eq!(code, EXIT_OK, "{err}");
        assert_eq!(
            out.trim_end(),
            "the second factor of \"alice\" is off, its passkeys are removed and every session of the account has ended; the person logs in with the password (reset-link makes a new one) and can enrol again; where the settings ask for a second factor, its time for that goes on with the rest (user get), and user release gives it the whole time\nits API tokens and its links to a sign-in provider stay: if somebody else had the account, look at them too (token list alice, identity list alice)"
        );
        assert!(!db.has_second_factor(alice.id).unwrap());
        let (_, out, _) = call(&["2fa-status", "alice"], &env);
        assert_eq!(
            out.trim_end(),
            format!("authenticator: off\npasskeys: 0\nrecovery codes left: 0\n{OPEN}")
        );
        assert_eq!(
            call(&["2fa-reset", "bob"], &env).2.trim_end(),
            "no account is named \"bob\""
        );
        assert!(
            call(&["2fa-status", "Bob"], &env)
                .2
                .starts_with("\"Bob\" is not a login name: ")
        );
        let (code, _, err) = call(&["2fa-reset", "alice"], &MapEnvironment::default());
        assert_eq!(code, EXIT_FAILURE);
        assert!(err.starts_with("invalid configuration:"), "{err}");
        let blocked = tempfile::tempdir().unwrap();
        std::fs::create_dir(blocked.path().join("stuffcloud.sqlite3")).unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://app.example.com")
            .with("STUFFCLOUD_DATA_DIR", blocked.path().to_str().unwrap());
        assert!(
            call(&["2fa-status", "alice"], &env)
                .2
                .starts_with("cannot open the database")
        );
        // Each needs exactly one login name.
        for command in ["2fa-status", "2fa-reset"] {
            assert_eq!(call(&[command], &env).0, EXIT_USAGE);
            assert_eq!(call(&[command, "a", "b"], &env).0, EXIT_USAGE);
        }
    }

    #[test]
    fn reset_link_prints_a_link_for_an_account() {
        let dir = tempfile::tempdir().unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://app.example.com")
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap());
        // Before the first start the database is not ready.
        let (code, out, err) = call(&["reset-link", "alice"], &env);
        assert_eq!(code, EXIT_FAILURE);
        assert_eq!(out, "");
        assert!(
            err.starts_with("the database is not ready (start the app once): "),
            "{err}"
        );
        let config = config::from_env(&env).unwrap();
        let db = Database::open(&config.database_path()).unwrap();
        let _ = db.migrate().unwrap();
        let _ = db
            .create_user(
                "alice",
                stuffcloud_core::session::UserKind::Person,
                Role::User,
                None,
                1,
            )
            .unwrap();
        let _ = db
            .create_user(
                "robot",
                stuffcloud_core::session::UserKind::Service,
                Role::User,
                None,
                1,
            )
            .unwrap();
        let (code, out, err) = call(&["reset-link", "alice"], &env);
        assert_eq!(code, EXIT_OK, "{err}");
        assert!(
            out.starts_with("https://app.example.com/password-reset#token="),
            "{out}"
        );
        assert!(out.contains("\nvalid once until "), "{out}");
        assert_eq!(
            call(&["reset-link", "bob"], &env).2.trim_end(),
            "no account is named \"bob\""
        );
        assert_eq!(
            call(&["reset-link", "robot"], &env).2.trim_end(),
            "\"robot\" is a service account, which has no password"
        );
        // An admin account gets its link only here, never through the API.
        let _ = db
            .create_user(
                "root",
                stuffcloud_core::session::UserKind::Person,
                Role::Admin,
                None,
                1,
            )
            .unwrap();
        let (code, out, err) = call(&["reset-link", "root"], &env);
        assert_eq!(code, EXIT_OK, "{err}");
        assert!(out.starts_with("https://app.example.com/password-reset#token="));
        assert_eq!(
            call(&["reset-link", "Bob"], &env).2.trim_end(),
            "\"Bob\" is not a login name: character 0 is not one of a-z, 0-9, '.', '_' or '-' (lowercase only)"
        );
        let (code, _, err) = call(&["reset-link", "alice"], &MapEnvironment::default());
        assert_eq!(code, EXIT_FAILURE);
        assert!(err.starts_with("invalid configuration:"), "{err}");
        let blocked = tempfile::tempdir().unwrap();
        std::fs::create_dir(blocked.path().join("stuffcloud.sqlite3")).unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "https://app.example.com")
            .with("STUFFCLOUD_DATA_DIR", blocked.path().to_str().unwrap());
        assert!(
            call(&["reset-link", "alice"], &env)
                .2
                .starts_with("cannot open the database")
        );
        // The command needs exactly one login name.
        assert_eq!(call(&["reset-link"], &env).0, EXIT_USAGE);
        assert_eq!(call(&["reset-link", "a", "b"], &env).0, EXIT_USAGE);
    }

    #[test]
    fn start_reports_a_busy_port() {
        let dir = tempfile::tempdir().unwrap();
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let env = MapEnvironment::default()
            .with("STUFFCLOUD_APP_URL", "http://stuff.localhost")
            .with("STUFFCLOUD_DATA_DIR", dir.path().to_str().unwrap())
            .with(
                "STUFFCLOUD_LISTEN",
                &taken.local_addr().unwrap().to_string(),
            );
        let config = config::from_env(&env).unwrap();
        let error = refusal(&config);
        assert!(error.starts_with("cannot listen on 127.0.0.1:"), "{error}");
    }
}
