//! Feeds arbitrary bytes to the parsers of a zone: its key, its document and the query of its held names, and to those of what a client sends about
//! its sites. Fails on a panic and on an accepted value that breaks a rule of `stuffcloud_core::zone` or `stuffcloud_core::site_request`.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::Subdomain;
use stuffcloud_core::account::{MAX_PASSWORD_BYTES, normalize_password};
use stuffcloud_core::body::{Writable, canonical, parse_action, parse_writable};
use stuffcloud_core::held_name::{HeldNameQuery, MAX_AFTER_LEN};
use stuffcloud_core::list_query::MAX_PAGE;
use stuffcloud_core::path::MAX_PATH_BYTES;
use stuffcloud_core::site_request::{
    FileQuery, LifetimeRequest, MIN_SITE_PASSWORD_CHARS, NewAnonymousSiteRequest, NewSiteRequest,
    PublishRequest, SitePasswordRequest, SiteQuery, TextQuery,
};
use stuffcloud_core::zone::{
    Domain, MAX_DOMAIN_LEN, MAX_SITE_BASE_LEN, Zone, derived_names, label_towards, site_address,
    site_base,
};

fn check_domain(domain: &Domain) {
    let text = domain.as_str();
    assert!(text.len() <= MAX_SITE_BASE_LEN);
    assert!(text.contains('.'));
    assert!(
        text.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    );
    for label in text.split('.') {
        assert!((1..=63).contains(&label.len()));
        assert!(!label.starts_with('-') && !label.ends_with('-'));
    }
    assert!(text.parse::<std::net::IpAddr>().is_err());
    let site = site_address(&"a".repeat(63), text);
    assert!(site.len() <= MAX_DOMAIN_LEN);
    assert!(label_towards(text, &site).is_some());
    assert_eq!(label_towards(text, text), None);
}

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        if let Ok(domain) = Domain::parse(text) {
            assert_eq!(domain.as_str(), text);
            check_domain(&domain);
        }
        if let Ok(query) = HeldNameQuery::parse(Some(text)) {
            assert!((1..=MAX_PAGE).contains(&query.limit));
            let after = query.after.unwrap_or_default();
            assert!(after.len() <= MAX_AFTER_LEN && !after.chars().any(char::is_control));
        }
        if let Ok(query) = SiteQuery::parse(Some(text)) {
            assert!((1..=MAX_PAGE).contains(&query.limit));
            assert!(query.after >= 0);
        }
        if let Ok(query) = FileQuery::parse(Some(text)) {
            assert!((1..=MAX_PAGE).contains(&query.limit));
            let after = query.after.unwrap_or_default();
            assert!(after.len() <= MAX_PATH_BYTES && !after.chars().any(char::is_control));
        }
        if let Ok(query) = TextQuery::parse(Some(text)) {
            // Nothing is made up: what it says was written, or written with escapes.
            let has = |word: &str| text.contains('%') || text.contains(word);
            assert!(!query.dry_run || has("dry_run=true"));
            assert!(!query.replace_files || has("replace_files=true"));
            assert!(query.lifetime.is_none() || has("lifetime="));
        }
        // An address from outside, such as the one of the app.
        if let Some(label) = label_towards("example.org", text) {
            assert!(!label.is_empty() && !label.contains('.'));
            assert_eq!(derived_names("example.org", text, [], []).len(), 1);
            assert_eq!(
                derived_names("example.org", "example.com", [text], []).len(),
                1
            );
        }
    }
    if let Ok(new) = parse_action::<NewSiteRequest>(data) {
        check_domain(&Domain::parse(&new.zone).unwrap());
    }
    if let Ok(new) = parse_action::<NewAnonymousSiteRequest>(data) {
        check_domain(&Domain::parse(&new.zone).unwrap());
    }
    if let Ok(request) = parse_action::<LifetimeRequest>(data) {
        assert!(request.chosen().is_some());
    }
    if let Ok(request) = parse_action::<PublishRequest>(data) {
        assert_eq!(request.chosen().is_some(), request.lifetime.is_some());
    }
    if let Ok(request) = parse_action::<SitePasswordRequest>(data) {
        assert!(request.password.len() <= MAX_PASSWORD_BYTES);
        assert!(normalize_password(&request.password).chars().count() >= MIN_SITE_PASSWORD_CHARS);
        assert!(!request.password.contains(char::is_control));
        assert_eq!(format!("{request:?}"), "SitePasswordRequest { .. }");
    }
    let Ok(zone) = parse_writable::<Zone>(data) else {
        return;
    };
    assert!(zone.validate().is_empty());
    let domain = Domain::parse("example.org").unwrap();
    if zone.check_for(&domain).is_ok() {
        // The base of a zone is itself a domain that another zone could have.
        check_domain(&Domain::parse(&site_base(&domain, zone.sub_level.as_deref())).unwrap());
    }
    for name in &zone.reserved_names {
        assert_eq!(
            Subdomain::parse(&name.to_ascii_lowercase()),
            Subdomain::parse(name)
        );
    }
    let stored = canonical(&zone.clone().canonical());
    let read: Zone = parse_writable(stored.as_bytes()).unwrap();
    assert_eq!(canonical(&read.canonical()), stored);
});
