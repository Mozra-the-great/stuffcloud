//! What is sent to a provider: the address the browser goes to and the exchange of the code.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use stuffcloud_core::oidc::OPENID_SCOPE;
use stuffcloud_core::secret::Secret;
use stuffcloud_core::token::Token;
use url::form_urlencoded::{Serializer, byte_serialize};

use crate::provider::{ClientAuth, Provider};
use crate::token::SKEW_MS;

/// The oldest login at the provider, in seconds, that a step-up or a link takes: as old as [`crate::verify`] allows. Not
/// 0, which means the same as `prompt=login`: authentik (2026.11) asks because of either only once in a
/// session of its own and answers with the old login after that, but it always looks at another age.
const MAX_AGE_SECONDS: i64 = SKEW_MS / 1000;

/// A login that begins.
#[derive(Debug, Clone, Copy)]
pub struct Authorization<'a> {
    /// Our client id.
    pub client_id: &'a str,
    /// Where the provider sends the browser back to.
    pub redirect_uri: &'a str,
    /// The scopes besides `openid`.
    pub scopes: &'a [String],
    /// Names this login in the answer.
    pub state: &'a Token,
    /// Names this login in the ID token.
    pub nonce: &'a Token,
    /// The PKCE verifier; only its hash is sent.
    pub verifier: &'a Token,
    /// Whether the person has to log in to the provider again, whatever session they have there.
    pub reauthenticate: bool,
}

/// The PKCE challenge of a verifier (RFC 7636, section 4.2, S256).
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The address the browser goes to.
#[must_use]
pub fn authorization_url(provider: &Provider, login: &Authorization<'_>) -> String {
    let mut scope = OPENID_SCOPE.to_owned();
    for more in login.scopes {
        scope.push(' ');
        scope.push_str(more);
    }
    let mut query = Serializer::new(String::new());
    let _query = query
        .append_pair("response_type", "code")
        .append_pair("client_id", login.client_id)
        .append_pair("redirect_uri", login.redirect_uri)
        .append_pair("scope", &scope)
        .append_pair("state", &login.state.to_hex())
        .append_pair("nonce", &login.nonce.to_hex())
        .append_pair("code_challenge", &challenge(&login.verifier.to_hex()))
        .append_pair("code_challenge_method", "S256");
    if login.reauthenticate {
        let _query = query
            .append_pair("prompt", "login")
            .append_pair("max_age", &MAX_AGE_SECONDS.to_string());
    }
    format!(
        "{}?{}",
        provider.authorization_endpoint.as_str(),
        query.finish()
    )
}

/// The exchange of a code.
#[derive(Clone, Copy)]
pub struct Exchange<'a> {
    /// Our client id.
    pub client_id: &'a str,
    /// The client secret; `None` for a public client.
    pub client_secret: Option<&'a Secret>,
    /// The redirect URI the login began with.
    pub redirect_uri: &'a str,
    /// The code the browser brought back.
    pub code: &'a str,
    /// The PKCE verifier of the login.
    pub verifier: &'a Token,
}

/// The request to the token endpoint.
#[derive(Debug)]
pub struct TokenRequest {
    /// The value of the `Authorization` header, if there is one.
    pub authorization: Option<Secret>,
    /// The body, `application/x-www-form-urlencoded`.
    pub body: Secret,
}

/// The request that exchanges a code.
#[must_use]
pub fn token_request(provider: &Provider, exchange: &Exchange<'_>) -> TokenRequest {
    let mut body = Serializer::new(String::new());
    let _body = body
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", exchange.code)
        .append_pair("redirect_uri", exchange.redirect_uri)
        .append_pair("code_verifier", &exchange.verifier.to_hex());
    let mut authorization = None;
    match (exchange.client_secret, provider.client_auth) {
        (Some(secret), ClientAuth::Basic) => {
            // Both halves are form-encoded first (RFC 6749, section 2.3.1).
            let mut pair: String = byte_serialize(exchange.client_id.as_bytes()).collect();
            pair.push(':');
            pair.extend(byte_serialize(secret.expose().as_bytes()));
            let pair = Secret::new(pair);
            let header = format!("Basic {}", STANDARD.encode(pair.expose()));
            authorization = Some(Secret::new(header));
        }
        (Some(secret), ClientAuth::Post) => {
            let _body = body
                .append_pair("client_id", exchange.client_id)
                .append_pair("client_secret", secret.expose());
        }
        (None, _) => {
            let _body = body.append_pair("client_id", exchange.client_id);
        }
    }
    TokenRequest {
        authorization,
        body: Secret::new(body.finish()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of RFC 7636, appendix B.
    #[test]
    fn the_challenge_is_the_one_of_the_rfc() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
