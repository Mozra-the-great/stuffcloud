//! Domain types and validation for stuffcloud (docs/SPEC.md).
//!
//! This crate does no I/O: no files, no network, no clock, no randomness. Every
//! function is pure, which is what lets the unit, property, mutation and fuzz tests
//! in CI exercise it exhaustively. The `app` and `edge` services build on these
//! types, so input that reaches them has already passed the checks here.
//!
//! Each validated type can only be built through its `parse` function
//! ("parse, don't validate"): holding a [`SafeRelPath`] or a [`Subdomain`] is the
//! proof that the value obeys the rules documented on it.
//!
//! The API conventions of ADR 0010 that are pure functions live here too, so the
//! fuzz targets reach them without a database: entity tags and preconditions
//! ([`etag`]), the write query string ([`query`]), writable resource documents with
//! field errors ([`body`], [`field`]) and the settings groups ([`settings`], and which tools are
//! switched off: [`tool_switches`]; what the operator says about themselves: [`legal`]).
//!
//! The auth building blocks of A-02 (ADR 0005 addendum) are pure as well: secret tokens
//! ([`token`]), the `Authorization` header ([`authorization`]), the `__Host-` cookies and the `Cookie` header ([`cookie`]), the `Origin` and
//! CSRF checks ([`csrf`]) and session lifetimes, roles and account kinds ([`session`]).
//!
//! Authorisation (A-07) is pure too: permission names and token scopes ([`scope`]), the
//! permission matrix and the one decision function ([`policy`]) and the zone-level rules for
//! who may host where ([`hosting`]). The zones themselves, their settings and the names that are reserved
//! in them are [`zone`] (H-02), and the list of the names that are held after a site was deleted is [`held_name`].
//! The life of a site (H-05, ADR 0056) is a state machine ([`site_state`]); how long it may last, with the settings
//! group `lifetimes`, is [`lifetime`].
//!
//! Local accounts (A-03) add login names, e-mail addresses, the password policy and the
//! account request documents ([`account`]), the login throttle ([`throttle`]) and the client
//! address behind trusted proxies ([`client_ip`]). What an admin does with them, the role and the
//! state, the query of the list and the rule of the last admin, is [`admin_account`] (A-09). The
//! query of the audit log is [`audit`]; what the queries of lists have in common is [`list_query`].
//!
//! API tokens (A-08) add the token secret, its name, its writable shape and the rules of issuing
//! one ([`api_token`]); the per-token request pace is [`throttle::Pace`].
//!
//! The second factor (A-05) adds TOTP ([`totp`], with [`base32`]), recovery codes ([`recovery`])
//! and what a login, a confirmation and a step-up take and how long they count
//! ([`second_factor`]). The settings group that says who needs one is [`required_factor`] (#514, ADR 0077), and how
//! long an account may lack it is counted in [`factor_deadline`] (#566, ADR 0080).
//!
//! Passkeys (A-04) add the relying party of the app address, the passkey resource and the request
//! documents of the ceremonies ([`passkey`]); the signatures are checked in the `passkey` crate.
//!
//! The optional mailer (A-10) adds the `smtp` settings group ([`smtp`]) and the texts and the
//! retry schedule of the mails ([`mail`]).
//!
//! Single sign-on (A-06) adds the `oidc` settings group, the addresses of a provider and the roles its
//! groups give ([`oidc`]); its answers are checked in the `oidc` crate. Accounts that log in through the provider only, and for how
//! long after a login there, are [`provider_only`] (#526, ADR 0081).
//!
//! What the owner of an account is told about changes to the ways it is logged in to is in
//! [`sign_in_change`].
//!
//! Secrets in settings (#152) are a field type of their own: a reference, a write-only value or
//! the stored value ([`secret`]); the key file and the encryption of stored values are in
//! [`keyring`].
//!
//! The serving layer (H-03, ADR 0049) has the response headers ([`headers`]), the content types
//! ([`content_type`]), the files that tell Caddy which sites there are ([`site_route`]) and the part of the Caddy
//! configuration made from all of them ([`caddy`]).
//!
//! A hosted site has its states ([`site_state`]), its lifetime ([`lifetime`]), the days it stays online after its owner lost the
//! right to host it ([`hosting_period`], ADR 0078) and the documents a client sends about it ([`site_request`]). What `edge` reads of a visitor (H-19, ADR 0060): the address of the site ([`site_address`]), the
//! password ([`password_form`]) and the cookie that remembers it ([`site_pass`]); the pages of stuffcloud on a site
//! address are [`platform_page`]. The copy that an account gets of its sites is a ZIP archive ([`zip`]), and a new version
//! of a site can come as one ([`unzip`]).
//!
//! What a visitor reports about a site is [`site_report`], and what a moderator does with it [`moderation`] (H-11, ADR 0082).

pub mod account;
pub mod account_limits;
pub mod account_usage;
pub mod admin_account;
pub mod anonymous_sites;
pub mod api_token;
pub mod archive_settings;
pub mod audit;
pub mod authorization;
pub mod base32;
pub mod blocklist;
pub mod blocklist_limits;
pub mod body;
pub mod caddy;
pub mod client_ip;
pub mod content_type;
pub mod cookie;
pub mod csrf;
pub mod easy_password;
pub mod etag;
pub mod factor_deadline;
pub mod field;
pub mod headers;
pub mod held_name;
pub mod hidden_char;
pub mod hosting;
pub mod hosting_period;
pub mod keyring;
pub mod lean;
pub mod legal;
pub mod lifetime;
pub mod list_query;
pub mod mail;
pub mod moderation;
pub mod oidc;
pub mod oidc_login;
pub mod passkey;
pub mod password_form;
pub mod path;
pub mod platform_page;
pub mod policy;
pub mod provider_only;
pub mod query;
pub mod read_once;
pub mod recovery;
pub mod required_factor;
pub mod scope;
pub mod second_factor;
pub mod secret;
pub mod session;
pub mod settings;
pub mod sign_in_change;
pub mod site_address;
pub mod site_pass;
pub mod site_report;
pub mod site_request;
pub mod site_route;
pub mod site_state;
pub mod site_text;
pub mod smtp;
pub mod subdomain;
pub mod text_settings;
pub mod throttle;
pub mod token;
pub mod tool_switches;
pub mod totp;
pub mod unzip;
pub mod zip;
pub mod zone;

pub use path::{PathError, SafeRelPath};
pub use subdomain::{Subdomain, SubdomainError};
