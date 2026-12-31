//! Integration tests of the `app` crate: the router against a temporary database, the log
//! redaction over a real socket, and the binary as a process. One test binary, so the
//! shared helpers in `common` are compiled once.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

mod account_archive;
mod account_data;
mod account_files;
mod accounts;
mod anonymous_sites;
mod anonymous_texts;
mod appearance;
#[path = "../../../text/tests/attacks/mod.rs"]
#[expect(dead_code, reason = "the tests of the page use the rest of it")]
mod attacks;
mod audit;
mod auth;
#[path = "../../../passkey/tests/authenticator/mod.rs"]
mod authenticator;
mod authz;
mod bodies;
mod common;
mod conventions;
#[path = "../../../core/tests/crafted/mod.rs"]
#[expect(dead_code, reason = "the tests of the reader use the rest of it")]
mod crafted;
mod easy_passwords;
mod edit_links;
mod ended;
mod factor_deadline;
mod fake_provider;
mod hosted;
mod hosting_loss;
mod legal;
mod limits;
mod mail;
mod oidc;
mod operations;
mod passkeys;
mod process;
#[path = "../../../oidc/tests/provider/mod.rs"]
mod provider;
mod provider_only;
mod reports;
mod required_factor;
mod second_factor;
mod secrets;
mod session_cookies;
mod session_list;
mod sign_in_changes;
mod site_archive;
mod site_conversions;
mod site_passwords;
mod site_routes;
mod site_store;
mod site_store_id;
mod site_texts;
mod sites;
mod slow_clients;
#[path = "../../../text/tests/strict/mod.rs"]
#[expect(dead_code, reason = "the tests of the page use the rest of it")]
mod strict;
mod texts_once;
mod tokens;
mod tool_switches;
mod totp_secrets;
#[path = "../../../core/tests/unzip/mod.rs"]
mod unzip;
mod usage;
mod users;
mod zones;
