//! Single sign-on (A-06, SPEC 6, ADR 0043): the checks of what an OpenID provider answers, and the
//! texts that are sent to it.
//!
//! - [`Provider::read`] takes a discovery document only when it names the configured issuer and keeps
//!   every endpoint on its origin.
//! - [`KeySet::read`] takes the keys we can use, for [`ALGORITHMS`] only.
//! - [`verify`] says who logged in, or why the ID token does not say so. The signature is checked by
//!   the library `jsonwebtoken`; form, header and claims are read here, strictly.
//! - [`authorization_url`] and [`token_request`] build the two requests of the authorization code
//!   flow with PKCE.
//!
//! The crate is pure: no connection, no clock, no randomness, no storage, no log line. Whether a login
//! is still open and whose browser began it is the caller's to know.

mod json;
mod keys;
mod provider;
mod request;
mod token;

pub use keys::{ALGORITHMS, KeySet, MAX_KEYS};
pub use provider::{ClientAuth, DiscoveryError, Provider};
pub use request::{Authorization, Exchange, TokenRequest, authorization_url, token_request};
pub use token::{
    Expected, Identity, MAX_ID_TOKEN_LEN, MAX_SUBJECT_LEN, Refusal, SKEW_MS, id_token, token_error,
    verify,
};
