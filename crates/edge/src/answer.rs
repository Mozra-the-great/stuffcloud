//! What `edge` answers. Each answer has a header set of `docs/security/hosting.md`, section 6.4, and holds nothing of the
//! request. This is the only place in `edge` that sets a cookie.

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{CONTENT_TYPE, HeaderName, HeaderValue, LOCATION, RETRY_AFTER, SET_COOKIE};
use hyper::{Response, StatusCode};
use stuffcloud_core::cookie::SetCookie;
use stuffcloud_core::headers::HeaderSet;
use stuffcloud_core::platform_page::{ERROR, PASSWORD, Page, UNKNOWN, WRONG_PASSWORD, WaitTexts};

/// An answer of `edge`.
pub type Answer = Response<Full<Bytes>>;

fn with_headers(status: StatusCode, set: HeaderSet, body: String) -> Answer {
    let mut answer = Response::new(Full::new(Bytes::from(body)));
    *answer.status_mut() = status;
    for (name, value) in set.headers() {
        // The names and values of the table are valid; a test compares every one.
        if let Ok(name) = HeaderName::from_bytes(name.as_bytes()) {
            let _new = answer
                .headers_mut()
                .insert(name, HeaderValue::from_static(value));
        }
    }
    answer
}

fn page(status: StatusCode, page: &Page<'_>) -> Answer {
    let set = if page.asks_password {
        HeaderSet::PageForm
    } else {
        HeaderSet::Page
    };
    let mut answer = with_headers(status, set, page.html());
    let html = HeaderValue::from_static("text/html; charset=utf-8");
    let _new = answer.headers_mut().insert(CONTENT_TYPE, html);
    answer
}

/// The one answer for everything that is not here: a name, an internal site on the side of the internet, a path, a method.
/// Caddy gives the same one.
#[must_use]
pub fn unknown() -> Answer {
    page(StatusCode::NOT_FOUND, &UNKNOWN)
}

/// Nobody gets in, because `edge` cannot know who may.
#[must_use]
pub fn unavailable() -> Answer {
    page(StatusCode::SERVICE_UNAVAILABLE, &ERROR)
}

/// A request that no page of ours sends.
#[must_use]
pub fn refused(status: StatusCode) -> Answer {
    page(status, &ERROR)
}

/// The visitor may pass. Caddy reads the status and nothing else.
#[must_use]
pub fn pass() -> Answer {
    with_headers(StatusCode::NO_CONTENT, HeaderSet::Page, String::new())
}

/// The process works and can read its file.
#[must_use]
pub fn healthy() -> Answer {
    pass()
}

/// The page that asks for the password.
#[must_use]
pub fn ask_password() -> Answer {
    page(StatusCode::UNAUTHORIZED, &PASSWORD)
}

/// The same after a wrong one.
#[must_use]
pub fn wrong_password() -> Answer {
    page(StatusCode::FORBIDDEN, &WRONG_PASSWORD)
}

/// The password was not looked at. `wait_ms` is the time until the next attempt.
#[must_use]
pub fn too_many_attempts(wait_ms: i64) -> Answer {
    let seconds = wait_ms.max(1).unsigned_abs().div_ceil(1000);
    let texts = WaitTexts::new(seconds);
    let mut answer = page(StatusCode::TOO_MANY_REQUESTS, &texts.page());
    let _new = answer
        .headers_mut()
        .insert(RETRY_AFTER, HeaderValue::from(seconds));
    answer
}

/// The password was right: the cookie, and the way to the site.
#[must_use]
pub fn unlocked(cookie: &SetCookie) -> Answer {
    let Ok(cookie) = HeaderValue::from_str(cookie.as_str()) else {
        return unavailable();
    };
    let mut answer = with_headers(StatusCode::SEE_OTHER, HeaderSet::Page, String::new());
    let headers = answer.headers_mut();
    let _new = headers.insert(LOCATION, HeaderValue::from_static("/"));
    let _new = headers.insert(SET_COOKIE, cookie);
    answer
}

/// The name of the header that sets a cookie, for the tests: `scripts/ci/check_cookies.py` lets no other file name it.
#[cfg(test)]
pub(crate) const COOKIE_HEADER: HeaderName = SET_COOKIE;
