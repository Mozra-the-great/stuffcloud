//! The address of a hosted site as a request names it: the `Host` header that `edge` gets (H-19, ADR 0060).
//!
//! Read as the web server reads it (`crate::caddy`): lower case, labels of `a-z`, `0-9` and `-`, a name and a site
//! base, and a port if there is one. Nothing is repaired: upper case, a dot at the end or a second header is no address, and
//! `edge` answers it like an unknown name.

use crate::csrf::{MAX_HOST_LEN, Origin, Scheme};
use crate::site_route::is_site_base;

/// The host of a site and the port it was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteAddress {
    host: String,
    port: Option<u16>,
}

/// A port as a browser writes it: digits without a leading zero.
fn port_of(digits: &str) -> Option<u16> {
    let plain = !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit());
    digits.parse().ok().filter(|_port| plain)
}

impl SiteAddress {
    /// The address in the values of the `Host` header. `None` unless there is exactly one and it can be that of a site.
    #[must_use]
    pub fn parse(values: &[&[u8]]) -> Option<Self> {
        let [one] = values else {
            return None;
        };
        let text = std::str::from_utf8(one).ok()?;
        let (host, port) = match text.split_once(':') {
            Some((host, digits)) => (host, Some(port_of(digits)?)),
            None => (text, None),
        };
        (host.len() <= MAX_HOST_LEN && host.contains('.') && is_site_base(host)).then(|| Self {
            host: host.to_owned(),
            port,
        })
    }

    /// The host without the port: `<name>.<site base>`.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Whether `origin` is that of this site. The scheme comes from the configuration, never from the request.
    #[must_use]
    pub fn is_origin(&self, scheme: Scheme, origin: &Origin) -> bool {
        origin.scheme() == scheme
            && origin.host() == self.host
            && origin.port() == self.port.unwrap_or(scheme.default_port())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<SiteAddress> {
        SiteAddress::parse(&[text.as_bytes()])
    }

    #[test]
    fn a_host_with_and_without_a_port() {
        let address = parse("holiday.example.org").unwrap();
        assert_eq!(
            (address.host(), address.port),
            ("holiday.example.org", None)
        );
        let address = parse("a-1.web.example.org:8080").unwrap();
        assert_eq!(address.host(), "a-1.web.example.org");
        assert_eq!(address.port, Some(8080));
        for (text, port) in [("a.b:1", 1), ("a.b:65535", 65_535)] {
            assert_eq!(parse(text).unwrap().port, Some(port));
        }
    }

    #[test]
    fn what_the_web_server_does_not_know_is_no_address() {
        for text in [
            "",
            "localhost",
            "Holiday.example.org",
            "holiday.example.org.",
            ".example.org",
            "a..b",
            "a_b.example.org",
            "a.b:",
            "a.b:0",
            "a.b:080",
            "a.b:+80",
            "a.b:65536",
            "a.b:80:80",
            "a.b:8x",
            "a.b/",
            " a.b",
            "a.b ",
            "a.b, c.d",
            "user@a.b",
            "[2001:db8::1]:80",
            "\u{e4}.example.org",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
        assert_eq!(SiteAddress::parse(&[b"a.\xff"]), None);
    }

    #[test]
    fn there_is_exactly_one_header() {
        assert_eq!(SiteAddress::parse(&[]), None);
        assert_eq!(SiteAddress::parse(&[b"a.b", b"a.b"]), None);
    }

    #[test]
    fn a_host_has_a_longest_length() {
        let longest = format!("{}.b", "a".repeat(MAX_HOST_LEN - 2));
        assert_eq!(parse(&longest).unwrap().host(), longest);
        assert_eq!(parse(&format!("a{longest}")), None);
    }

    #[test]
    fn the_origin_has_the_scheme_the_host_and_the_port() {
        let origin = |text: &str| Origin::parse(text.as_bytes()).unwrap();
        let plain = parse("a.example.org").unwrap();
        assert!(plain.is_origin(Scheme::Https, &origin("https://a.example.org")));
        assert!(plain.is_origin(Scheme::Https, &origin("https://a.example.org:443")));
        assert!(plain.is_origin(Scheme::Http, &origin("http://a.example.org")));
        assert!(!plain.is_origin(Scheme::Https, &origin("http://a.example.org")));
        assert!(!plain.is_origin(Scheme::Https, &origin("http://a.example.org:443")));
        assert!(!plain.is_origin(Scheme::Https, &origin("https://b.example.org")));
        assert!(!plain.is_origin(Scheme::Https, &origin("https://example.org")));
        assert!(!plain.is_origin(Scheme::Https, &origin("https://a.example.org:8443")));
        let with_port = parse("a.example.org:8443").unwrap();
        assert!(with_port.is_origin(Scheme::Https, &origin("https://a.example.org:8443")));
        assert!(!with_port.is_origin(Scheme::Https, &origin("https://a.example.org")));
    }
}
