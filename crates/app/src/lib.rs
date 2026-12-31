//! `app`: the LAN API of stuffcloud (SPEC 4 and 10, ADR 0010).
//!
//! - [`config`]: configuration from the environment, every secret also as `_FILE`.
//! - [`server`]: the axum router with its middleware ([`middleware`]) and the signal to stop.
//! - [`connections`]: the HTTP server: connections, slow clients, the stop.
//! - [`request_places`]: places for requests, and how slowly a JSON body may come.
//! - [`turned_away`]: the count and the log line of clients that had to go.
//! - [`resource`]: the resource conventions of ADR 0010 (idempotent `PUT`, `ETag` and
//!   preconditions, dry runs with a diff), built once for every resource; [`settings`] are
//!   the first resources that use them.
//! - [`access`]: the central authorisation: every route is registered with the requirement it
//!   declares, the guard in front of it asks the permission matrix of `stuffcloud-core`, and the
//!   table is checked against the OpenAPI document at startup (A-07).
//! - [`auth`]: authentication of every request (the `__Host-` session cookie, the `Origin` and
//!   CSRF checks of SPEC 5.5) and the session primitives the login flows use; [`sessions`]
//!   are the session endpoints (current session and CSRF token, logout, logout everywhere).
//! - [`accounts`]: local accounts (A-03): login, registration with the sign-up modes, password
//!   reset and change, the own profile; [`invitations`]: invitations and admin-issued reset
//!   links; [`password`]: Argon2id hashing, the dummy hash for unknown accounts and the offline
//!   breached-password list; [`throttle`]: the login throttles per client address and account;
//!   [`maintenance`]: the periodic purge of expired sessions and tokens.
//! - [`second_factor`]: the TOTP second factor, its recovery codes, the second login step and the
//!   step-up re-authentication (A-05).
//! - [`passkeys`]: passkeys (A-04): the relying party, the options of a ceremony and the stored
//!   passkeys as resources; [`passkey_api`]: their routes; [`ceremonies`]: the open ceremonies.
//! - [`single_sign_on`]: the login through an OpenID provider (A-06): what is known of the provider and
//!   the open logins; [`provider_client`]: the connection to it; [`identities`]: the linked accounts;
//!   [`oidc_api`]: their routes.
//! - [`tokens`]: API tokens and service accounts (A-08): secrets, who may issue what, the
//!   per-token rate limits; [`token_api`]: their routes.
//! - [`secrets`]: the write-only secrets of settings (#152): the operator's keys, encrypting and
//!   opening values, encrypting again under a new key; [`secrets_api`]: their routes.
//! - [`admin_accounts`]: the accounts of persons for an admin (A-09): the list, the role, disabling
//!   and enabling.
//! - [`account_data`] and [`account_deletion`]: a copy of everything stored about an account, and deleting
//!   it (A-11, ADR 0045).
//! - [`audit_api`]: the audit log for an admin (A-09): one route that reads, with filters and pages.
//! - [`session_list`]: the sessions of an account, to look at and to end (ADR 0075).
//! - [`sign_in_changes`]: the last changes to the ways the own account is logged in to (ADR 0040).
//! - [`mail`]: the optional mailer (A-10): a bounded queue in memory, a worker that issues the reset
//!   token and delivers the mail with retries; [`mail_api`]: `GET /api/v1/features` and the request
//!   for a reset link by e-mail.
//! - [`site_routes`]: the files that tell the web server which sites there are, kept as the database says
//!   (H-03, ADR 0050).
//! - [`site_passwords`]: the password of a site (H-04); [`edge_file`]: the file that tells `edge` about it (ADR 0063);
//!   [`text_reads`]: texts that can be read once, and the marks of `edge` that say that one was (#53, ADR 0074).
//! - [`report_files`]: takes over what `edge` leaves about reported sites; [`reports`]: the queue of the moderators and the ban
//!   of an owner; [`site_blocks`]: the blocked sites; [`blocklist`]: what no site may have, which `content_check` asks about everything that goes
//!   online (H-11, #55, ADR 0082 and 0084).
//! - [`sampler`]: the rate limit of log lines a client can trigger (refused cross-site requests).
//! - [`problem`]: RFC 9457 problem details, the only error format.
//! - [`health`], [`metrics`], [`telemetry`]: probes, Prometheus metrics, structured logs
//!   without client addresses or tokens.
//! - [`bootstrap`]: the one-time bootstrap from a configuration file.
//! - [`openapi`]: the OpenAPI document generated from the handlers.
//! - [`cli`]: the `stuffcloud-app` command line (`serve`, `healthcheck`, `openapi`, `permissions`, `reset-link`, `2fa-status`, `2fa-reset`, `sign-in-changes`, `passkey`, `identity`, `session`, `token`, `service-account`, `user`, `audit`, `secrets`).
//!
//! Database work runs on the blocking thread pool ([`state::AppState::db`]), never on an
//! async worker.

pub mod access;
mod account_archive;
pub mod account_data;
pub mod account_deletion;
pub mod account_limits;
pub mod account_sign_in;
pub mod account_usage;
pub mod accounts;
pub mod admin_accounts;
pub mod anonymous_sites;
mod archive_trial;
pub mod audit_api;
pub mod auth;
pub mod blocklist;
pub mod bootstrap;
pub mod ceremonies;
pub mod cli;
mod cli_audit;
mod cli_blocklist;
mod cli_identities;
mod cli_invitations;
mod cli_limits;
mod cli_reports;
mod cli_sessions;
mod cli_settings;
mod cli_sign_in_changes;
mod cli_sites;
mod cli_usage;
mod cli_user;
mod cli_zones;
pub mod config;
pub mod connections;
mod content_check;
pub mod edge_file;
pub mod edit_links;
pub mod health;
pub mod held_names;
mod held_time;
pub mod hosting;
pub mod hosting_loss;
pub mod identities;
mod incoming;
pub mod invitations;
pub mod mail;
pub mod mail_api;
pub(crate) mod mail_waiting;
pub mod maintenance;
pub mod metrics;
pub mod middleware;
pub mod oidc_api;
mod open_table;
pub mod openapi;
pub mod passkey_api;
pub mod passkeys;
pub mod password;
pub mod problem;
pub mod provider_client;
mod publisher;
pub mod report_files;
pub mod reports;
pub mod request_body;
pub mod request_places;
pub mod resource;
pub mod sampler;
pub mod second_factor;
pub mod secrets;
pub mod secrets_api;
pub mod server;
pub mod session_list;
pub mod sessions;
pub mod settings;
pub mod sign_in_changes;
pub mod single_sign_on;
pub mod site_archive;
pub mod site_blocks;
pub mod site_conversions;
pub mod site_files;
pub mod site_passwords;
pub mod site_routes;
pub mod site_texts;
pub mod site_work;
pub mod sites;
pub mod state;
pub mod stranded;
pub mod strangers;
pub mod telemetry;
pub mod text_answers;
pub mod text_reads;
pub mod text_shares;
pub mod throttle;
mod tls_provider;
pub mod token_api;
pub mod tokens;
pub mod turned_away;
mod waiting;
pub mod zones;

#[cfg(test)]
#[path = "../../core/tests/crafted/mod.rs"]
#[expect(dead_code, reason = "the tests of the reader use the rest of it")]
mod crafted;
