//! What a route takes as its body, and how much of it (#532).
//!
//! A route is registered with what it takes ([`Takes`]), next to who may use it: `Endpoints` in [`crate::access`] does not compile without,
//! so nobody can forget it. The guard in front of the route applies it, whatever the handler does. A JSON document is as large as the
//! largest one that the route accepts, with every character of every text written as `\u....` and with the `meta` of a `GET`; a test of the
//! integration tests builds that document for each route. `docs/api/permissions.md` lists what each route takes.
//!
//! How much memory the reading of a body needs besides is the matter of [`stuffcloud_core::lean`].

use axum::body::Body;
use axum::http::Request;
use axum::http::request::Parts;
use http_body_util::Limited;

const KIB: usize = 1024;

/// A few names, numbers and passwords: two passwords of 1024 bytes are the most.
pub const SMALL: usize = 16 * KIB;

/// What an `OpenID` provider sent back: a code of 4096 bytes and an issuer.
pub const PROVIDER_ANSWER: usize = 32 * KIB;

/// What moderators note about a site, and a message to its owner: 2 500 characters.
pub const MODERATION: usize = 32 * KIB;

/// The answer of a passkey that signed.
pub const PASSKEY_ANSWER: usize = 80 * KIB;

/// A new passkey: a client may send a chain of certificates with it, although nobody asks for one.
pub const NEW_PASSKEY: usize = 320 * KIB;

/// The sign-in provider, with a hundred groups that give a role.
pub const PROVIDER: usize = 256 * KIB;

/// The texts of the legal pages: 24 000 characters.
pub const LEGAL: usize = 320 * KIB;

/// A thousand names of sites.
pub const NAMES: usize = 512 * KIB;

/// A zone: a thousand names, a thousand accounts, and in `meta` what follows from the other zones, however many there are.
pub const ZONE: usize = 1024 * KIB;

/// What a route takes as its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    /// Nothing: whoever reads the body all the same gets an error as soon as there is one.
    Nothing,
    /// A JSON document of at most so many bytes, or fewer when `STUFFCLOUD_MAX_BODY_BYTES` is lower.
    Json(usize),
    /// What the handler reads piece by piece, with limits of its own for the length, the time and how many there are at once: files,
    /// archives and texts of sites.
    Pieces,
}

impl Takes {
    /// The request with a body that ends in an error behind the limit. `most` is that of the operator for every JSON document.
    #[must_use]
    pub fn limit(self, request: Request<Body>, most: usize) -> Request<Body> {
        let limit = match self {
            Self::Nothing => 0,
            Self::Json(limit) => limit.min(most),
            Self::Pieces => return request,
        };
        let mut request = request.map(|body| Body::new(Limited::new(body, limit)));
        let _none = request.extensions_mut().insert(BodyLimit(limit));
        request
    }

    /// The text for `docs/api/permissions.md`.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Nothing => "none".to_owned(),
            Self::Json(limit) => format!("{} KiB", limit.div_ceil(KIB)),
            Self::Pieces => "its own".to_owned(),
        }
    }
}

/// The limit of the body of a request, as the guard set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BodyLimit(usize);

/// How many bytes the body of a request may have. Without a guard in front of the handler, as in a few tests, the least that a route with a
/// document has.
#[must_use]
pub fn limit_of(parts: &Parts) -> usize {
    parts
        .extensions
        .get::<BodyLimit>()
        .map_or(SMALL, |limit| limit.0)
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;

    use super::*;

    const TEXT: &str = "0123456789";

    fn request() -> Request<Body> {
        Request::new(Body::from(TEXT))
    }

    #[tokio::test]
    async fn a_body_ends_at_the_limit_of_its_route() {
        for (takes, most, limit) in [
            (Takes::Nothing, 100, 0),
            (Takes::Json(9), 100, 9),
            (Takes::Json(10), 100, 10),
            (Takes::Json(100), 9, 9),
            (Takes::Json(100), 10, 10),
        ] {
            let (parts, body) = takes.limit(request(), most).into_parts();
            assert_eq!(limit_of(&parts), limit, "{takes:?}, {most}");
            // Also for a handler that asks for no limit.
            let read = to_bytes(body, usize::MAX).await;
            assert_eq!(read.is_ok(), limit >= TEXT.len(), "{takes:?}, {most}");
        }
        let (parts, body) = Takes::Pieces.limit(request(), 1).into_parts();
        assert_eq!(to_bytes(body, usize::MAX).await.unwrap(), TEXT);
        assert_eq!(limit_of(&parts), SMALL);
    }

    #[tokio::test]
    async fn no_body_is_fine_where_none_is_taken() {
        let request = Takes::Nothing.limit(Request::new(Body::empty()), 100);
        assert_eq!(to_bytes(request.into_body(), 100).await.unwrap(), "");
    }

    #[test]
    fn labels() {
        assert_eq!(Takes::Nothing.label(), "none");
        assert_eq!(Takes::Json(SMALL).label(), "16 KiB");
        assert_eq!(Takes::Json(SMALL + 1).label(), "17 KiB");
        assert_eq!(Takes::Pieces.label(), "its own");
    }
}
