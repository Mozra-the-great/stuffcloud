//! Feeds the values of `Host` headers (one per line; the last line is an `Origin`) to
//! `stuffcloud_core::site_address`. Fails on a panic and when an accepted address breaks a rule: there was one header, its
//! host is at its beginning byte for byte, has a dot and only the characters of a name, and the only origins that count as
//! its own are the ones that a browser would make of that very text.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::csrf::{Origin, Scheme};
use stuffcloud_core::site_address::SiteAddress;

fuzz_target!(|data: &[u8]| {
    let mut lines: Vec<&[u8]> = data.split(|byte| *byte == b'\n').collect();
    let origin = lines.pop().unwrap_or_default();
    let Some(address) = SiteAddress::parse(&lines) else {
        return;
    };
    assert_eq!(lines.len(), 1);
    let text = std::str::from_utf8(lines[0]).unwrap();
    let host = address.host();
    let rest = text.strip_prefix(host).unwrap();
    assert!(rest.is_empty() || rest[1..].parse::<u16>().unwrap() > 0 && rest.starts_with(':'));
    assert!(host.contains('.') && !host.starts_with('.') && !host.ends_with('.'));
    assert!(
        host.bytes().all(|byte| byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || b".-".contains(&byte))
    );
    for (scheme, name) in [(Scheme::Https, "https"), (Scheme::Http, "http")] {
        // A label can be longer than a browser allows (Caddy looks at its characters only). Then no origin is its own.
        let own = Origin::parse(format!("{name}://{text}").as_bytes());
        if let Ok(own) = &own {
            assert!(address.is_origin(scheme, own));
        }
        if let Ok(origin) = Origin::parse(origin) {
            assert_eq!(address.is_origin(scheme, &origin), own == Ok(origin));
        }
    }
});
