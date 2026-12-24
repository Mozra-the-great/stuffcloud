//! The discovery document of a provider (OpenID Connect Discovery 1.0).

use std::fmt;

use stuffcloud_core::oidc::ProviderUrl;

use crate::json::{lists, object, text};
use crate::keys::ALGORITHMS;

/// How the client proves itself when it exchanges a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAuth {
    /// The secret in the `Authorization` header (`client_secret_basic`).
    Basic,
    /// The secret in the body (`client_secret_post`).
    Post,
}

/// Why a discovery document cannot be used. Each is a mistake in the set-up, for the operator to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiscoveryError {
    /// Not a JSON object, or a name is there twice.
    Malformed,
    /// It describes another issuer than the configured one.
    Issuer,
    /// This endpoint is missing or is not an address on the origin of the issuer.
    Endpoint(&'static str),
    /// The provider does not know the authorization code flow.
    Flow,
    /// The provider says which PKCE methods it knows, and S256 is not among them.
    Pkce,
    /// The provider signs with none of the algorithms we take.
    Algorithm,
    /// The provider takes a client secret neither in the header nor in the body.
    ClientAuth,
}

impl fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed => f.write_str("the discovery document is not one JSON object"),
            Self::Issuer => f.write_str(
                "the discovery document names another issuer (it has to be the same letter by letter)",
            ),
            Self::Endpoint(name) => {
                write!(f, "{name} is missing or not on the origin of the issuer")
            }
            Self::Flow => f.write_str("the provider does not offer the authorization code flow"),
            Self::Pkce => f.write_str("the provider does not offer PKCE with S256"),
            Self::Algorithm => {
                f.write_str("the provider signs ID tokens with neither RS256 nor ES256")
            }
            Self::ClientAuth => f.write_str(
                "the provider takes the client secret neither as client_secret_basic nor as client_secret_post",
            ),
        }
    }
}

impl std::error::Error for DiscoveryError {}

/// What we use of a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    /// The issuer.
    pub issuer: ProviderUrl,
    /// Where the browser goes to log in.
    pub authorization_endpoint: ProviderUrl,
    /// Where a code is exchanged.
    pub token_endpoint: ProviderUrl,
    /// Where the keys are.
    pub jwks_uri: ProviderUrl,
    /// How the client secret is sent.
    pub client_auth: ClientAuth,
    /// Whether every answer to the browser names the issuer (RFC 9207), so one without it is refused.
    pub names_issuer: bool,
}

impl Provider {
    /// Reads the document that `issuer` answered with. Every endpoint has to be on the origin of the
    /// issuer: the client secret and every request go only there.
    ///
    /// # Errors
    ///
    /// The first thing that is wrong.
    pub fn read(document: &[u8], issuer: &ProviderUrl) -> Result<Self, DiscoveryError> {
        let members = object(document).ok_or(DiscoveryError::Malformed)?;
        if text(&members, "issuer") != Some(issuer.as_str()) {
            return Err(DiscoveryError::Issuer);
        }
        let endpoint = |name: &'static str| {
            text(&members, name)
                .and_then(|address| ProviderUrl::parse(address).ok())
                .filter(|address| address.origin() == issuer.origin())
                .ok_or(DiscoveryError::Endpoint(name))
        };
        let authorization_endpoint = endpoint("authorization_endpoint")?;
        let token_endpoint = endpoint("token_endpoint")?;
        let jwks_uri = endpoint("jwks_uri")?;
        if lists(&members, "response_types_supported", "code") != Some(true) {
            return Err(DiscoveryError::Flow);
        }
        // A provider that says nothing is asked with S256 all the same.
        if lists(&members, "code_challenge_methods_supported", "S256") == Some(false) {
            return Err(DiscoveryError::Pkce);
        }
        let signs =
            |name| lists(&members, "id_token_signing_alg_values_supported", name) == Some(true);
        if !ALGORITHMS.into_iter().any(signs) {
            return Err(DiscoveryError::Algorithm);
        }
        let takes = |method| lists(&members, "token_endpoint_auth_methods_supported", method);
        let client_auth = match (takes("client_secret_basic"), takes("client_secret_post")) {
            // Without the list it is the header (section 3).
            (None | Some(true), _) => ClientAuth::Basic,
            (_, Some(true)) => ClientAuth::Post,
            _ => return Err(DiscoveryError::ClientAuth),
        };
        let names_issuer = members
            .get("authorization_response_iss_parameter_supported")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or_default();
        Ok(Self {
            issuer: issuer.clone(),
            authorization_endpoint,
            token_endpoint,
            jwks_uri,
            client_auth,
            names_issuer,
        })
    }
}
