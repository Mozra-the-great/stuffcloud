//! Tests of [`crate::zone`].

use serde_json::{Value, json};

use super::*;
use crate::body::{BodyError, canonical, parse_writable};

fn domain(text: &str) -> Domain {
    Domain::parse(text).unwrap()
}

fn label(position: usize, error: LabelError) -> DomainError {
    DomainError::Label { position, error }
}

/// The pointers, codes and texts of the errors of a zone document with `changes`.
fn errors(changes: &Value) -> Vec<(String, FieldErrorCode, String)> {
    let mut document = serde_json::to_value(Zone::default()).unwrap();
    for (field, value) in changes.as_object().unwrap() {
        document[field] = value.clone();
    }
    match parse_writable::<Zone>(document.to_string().as_bytes()) {
        Ok(_) => Vec::new(),
        Err(BodyError::Invalid(errors)) => errors
            .into_iter()
            .map(|error| (error.pointer.as_str().to_owned(), error.code, error.detail))
            .collect(),
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn domains_that_are_fine() {
    for text in [
        "example.com",
        "a.example",
        "sites.example.org",
        "3com.example",
        "a-b.example",
        "home.arpa",
        "xn--mnchen-3ya.example",
        "example.xn--p1ai",
    ] {
        assert_eq!(domain(text).as_str(), text);
        assert_eq!(domain(text).to_string(), text);
    }
}

#[test]
fn domains_that_are_none() {
    for (text, error) in [
        ("", label(1, LabelError::Length(0))),
        ("example", DomainError::SingleLabel),
        ("localhost", DomainError::SingleLabel),
        (".example.com", label(1, LabelError::Length(0))),
        ("example.com.", label(3, LabelError::Length(0))),
        ("example..com", label(2, LabelError::Length(0))),
        ("Example.com", label(1, LabelError::Character)),
        ("*.example.com", label(1, LabelError::Character)),
        ("example.com:8080", label(2, LabelError::Character)),
        ("https://example.com", label(1, LabelError::Character)),
        ("example.com/x", label(2, LabelError::Character)),
        (" example.com", label(1, LabelError::Character)),
        ("ex_ample.com", label(1, LabelError::Character)),
        ("m\u{fc}nchen.example", label(1, LabelError::Character)),
        ("\u{435}xample.com", label(1, LabelError::Character)),
        ("example.com\n", label(2, LabelError::Character)),
        ("-a.example", label(1, LabelError::HyphenAtEdge)),
        ("a-.example", label(1, LabelError::HyphenAtEdge)),
        ("a.xn--", label(2, LabelError::HyphenAtEdge)),
        ("ab--c.example", label(1, LabelError::EncodedShape)),
        ("192.0.2.1", DomainError::LastLabel),
        ("[2001:db8::1]", label(1, LabelError::Character)),
        ("example.0x7f", DomainError::LastLabel),
        ("example.1a", DomainError::LastLabel),
    ] {
        assert_eq!(Domain::parse(text), Err(error), "{text:?}");
    }
}

#[test]
fn the_lengths_of_a_domain_are_bounded() {
    let longest = "a".repeat(63);
    assert_eq!(MAX_SITE_BASE_LEN, 189);
    assert!(Domain::parse(&format!("{longest}.example")).is_ok());
    assert_eq!(
        Domain::parse(&format!("a{longest}.example")),
        Err(label(1, LabelError::Length(64)))
    );
    // 63 + 1 + 63 + 1 + 61 = 189.
    let full = format!("{longest}.{longest}.{}", "a".repeat(61));
    assert_eq!(full.len(), 189);
    assert!(Domain::parse(&full).is_ok());
    assert_eq!(
        Domain::parse(&format!("{full}a")),
        Err(DomainError::TooLong(190))
    );
    // The longest name below the longest base is a domain name of the greatest length.
    assert_eq!(site_address(&longest, &full).len(), MAX_DOMAIN_LEN);
}

#[test]
fn messages_name_the_rule() {
    for (error, text) in [
        (
            DomainError::TooLong(190),
            "it has 190 characters, at most 189 leave room for the names of sites",
        ),
        (
            DomainError::SingleLabel,
            "it has only one label; example.com has two",
        ),
        (
            DomainError::LastLabel,
            "its last label does not start with a letter",
        ),
        (
            label(2, LabelError::Length(0)),
            "label 2: it has 0 characters, 1 to 63 fit",
        ),
        (
            label(1, LabelError::Character),
            "label 1: it has a character other than a-z, 0-9 or '-'",
        ),
        (
            label(1, LabelError::HyphenAtEdge),
            "label 1: it starts or ends with '-'",
        ),
        (
            label(3, LabelError::EncodedShape),
            "label 3: it has '--' at positions 3 and 4",
        ),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn site_bases_and_addresses() {
    let zone = domain("example.org");
    assert_eq!(site_base(&zone, None), "example.org");
    assert_eq!(site_base(&zone, Some("web")), "web.example.org");
    assert_eq!(
        site_address("docs", "web.example.org"),
        "docs.web.example.org"
    );
}

/// The table of `docs/security/hosting.md` section 5.1, and the names next to it.
#[test]
fn the_label_towards_an_address() {
    for (base, address, expected) in [
        ("example.org", "stuff.example.org", Some("stuff")),
        ("example.org", "a.stuff.example.org", Some("stuff")),
        ("example.org", "example.org", None),
        ("example.org", "web.example.org", Some("web")),
        ("web.example.org", "stuff.example.org", None),
        ("web.example.org", "example.org", None),
        ("example.org", "stuffexample.org", None),
        ("example.org", "stuff.example.com", None),
        ("example.org", "stuff.example.org.", Some("stuff")),
        ("example.org", ".example.org", None),
        ("example.org", "", None),
        ("example.org", "localhost", None),
        ("example.org", "[2001:db8::1]", None),
    ] {
        assert_eq!(
            label_towards(base, address),
            expected,
            "{address} in {base}"
        );
    }
}

#[test]
fn derived_names_come_from_the_app_and_the_other_zones() {
    let name = |name: &str, from, address: &str| DerivedName {
        name: name.to_owned(),
        from,
        address: address.to_owned(),
    };
    let bases = [
        "web.example.org",
        "example.org",
        "a.web.example.org",
        "example.com",
    ];
    assert_eq!(
        derived_names("example.org", "stuff.example.org", [], bases),
        [
            name("stuff", DerivedFrom::App, "stuff.example.org"),
            name("web", DerivedFrom::Zone, "a.web.example.org"),
            name("web", DerivedFrom::Zone, "web.example.org"),
        ]
    );
    assert_eq!(
        derived_names("web.example.org", "stuff.example.org", [], bases),
        [name("a", DerivedFrom::Zone, "a.web.example.org")]
    );
    assert_eq!(derived_names("example.com", "example.com", [], bases), []);
    // An address the app had counts like the one it has.
    assert_eq!(
        derived_names(
            "example.org",
            "stuff.example.net",
            ["old.example.org", "stuff.example.net", "a.web.example.org"],
            ["web.example.org"]
        ),
        [
            name("old", DerivedFrom::FormerApp, "old.example.org"),
            name("web", DerivedFrom::FormerApp, "a.web.example.org"),
            name("web", DerivedFrom::Zone, "web.example.org"),
        ]
    );
    assert_eq!(
        serde_json::to_value(DerivedFrom::FormerApp).unwrap(),
        json!("former_app")
    );
    assert_eq!(
        serde_json::to_value(name("web", DerivedFrom::Zone, "web.example.org")).unwrap(),
        json!({"name": "web", "from": "zone", "address": "web.example.org"})
    );
    assert_eq!(
        serde_json::to_value(DerivedFrom::App).unwrap(),
        json!("app")
    );
}

/// One test per layer (ZT-11 of the threat model); the built-in layer is the type.
#[test]
fn every_layer_reserves_a_name() {
    let instance = ReservedNames {
        names: vec!["intranet".to_owned()],
    };
    let zone = Zone {
        reserved_names: vec!["vault".to_owned()],
        ..Zone::default()
    };
    let derived = derived_names(
        "example.org",
        "stuffing.example.org",
        ["oldest.example.org"],
        ["web.example.org"],
    );
    let layer =
        |name: &str| reserved_by(&Subdomain::parse(name).unwrap(), &instance, &zone, &derived);
    assert_eq!(Subdomain::parse("www"), Err(SubdomainError::Reserved));
    assert_eq!(layer("intranet"), Some(ReservedBy::Instance));
    assert_eq!(layer("vault"), Some(ReservedBy::Zone));
    assert_eq!(layer("stuffing"), Some(ReservedBy::Derived));
    assert_eq!(layer("web"), Some(ReservedBy::Derived));
    assert_eq!(layer("oldest"), Some(ReservedBy::Derived));
    assert_eq!(layer("vaults"), None);
    assert_eq!(layer("example"), None);
}

#[test]
fn a_name_is_held_for_ninety_days() {
    assert_eq!(held_until(0), 90 * 24 * 60 * 60 * 1000);
    assert_eq!(held_until(5) - held_until(0), 5);
    assert_eq!(held_until(i64::MAX), i64::MAX);
}

/// ADR 0055: only a site that was published for a day leaves a hold.
#[test]
fn a_name_is_held_only_after_a_day_in_public() {
    const HOUR: i64 = 60 * 60 * 1000;
    let deleted = 1000 * HOUR;
    let hold = |first| name_hold(first, deleted);
    let ninety_days = Some(deleted + 90 * 24 * HOUR);
    assert_eq!(hold(None), None);
    assert_eq!(hold(Some(deleted)), None);
    assert_eq!(hold(Some(deleted - 24 * HOUR + 1)), None);
    assert_eq!(hold(Some(deleted - 24 * HOUR)), ninety_days);
    assert_eq!(hold(Some(0)), ninety_days);
    // The clock jumped back: nobody knows for how long the site was there.
    assert_eq!(hold(Some(deleted + 1)), ninety_days);
    assert_eq!(name_hold(Some(i64::MIN), i64::MAX), Some(i64::MAX));
}

#[test]
fn the_defaults_are_those_of_the_spec() {
    let zone = Zone::default();
    assert_eq!(
        serde_json::to_value(&zone).unwrap(),
        json!({
            "sub_level": null,
            "enabled": true,
            "hosting_roles": ["user", "moderator", "admin"],
            "hosting_accounts": null,
            "anonymous_hosting": false,
            "public_sites": false,
            "reserved_names": [],
            "interstitial": true,
            "dns_provider": null,
        })
    );
    assert_eq!(zone.validate(), []);
    assert_eq!(zone.policy(), ZonePolicy::default());
    let fields: BTreeSet<&str> = Zone::FIELDS.iter().copied().collect();
    let document = serde_json::to_value(&zone).unwrap();
    let written: BTreeSet<&str> = document
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(fields, written);
}

/// The example of SPEC 10.6, with `auth` which is also built in.
#[test]
fn a_full_document_is_read() {
    let document = json!({
        "sub_level": "web",
        "enabled": false,
        "hosting_roles": ["admin", "user"],
        "hosting_accounts": ["deploy", "alice"],
        "anonymous_hosting": true,
        "public_sites": true,
        "reserved_names": ["vault", "auth"],
        "interstitial": false,
        "dns_provider": "example-dns",
        "meta": {"id": 1},
    });
    let zone: Zone = parse_writable(document.to_string().as_bytes()).unwrap();
    assert_eq!(
        zone.hosting_accounts,
        Some(vec!["deploy".to_owned(), "alice".to_owned()])
    );
    let sorted = zone.canonical();
    assert_eq!(sorted.hosting_roles, [Role::User, Role::Admin]);
    assert_eq!(
        sorted.hosting_accounts,
        Some(vec!["alice".to_owned(), "deploy".to_owned()])
    );
    assert_eq!(sorted.reserved_names, ["auth", "vault"]);
    let policy = sorted.policy();
    assert_eq!(
        policy,
        ZonePolicy {
            enabled: false,
            hosting_roles: [Role::User, Role::Admin].into_iter().collect(),
            hosting_accounts: Some(["alice", "deploy"].map(str::to_owned).into_iter().collect()),
            anonymous_hosting: true,
            public_sites: true,
        }
    );
    // Another order is the same document.
    let swapped = Zone {
        reserved_names: vec!["vault".to_owned(), "auth".to_owned()],
        ..sorted.clone()
    };
    assert_ne!(canonical(&swapped), canonical(&sorted));
    assert_eq!(canonical(&swapped.canonical()), canonical(&sorted));
}

#[test]
fn every_field_is_required() {
    for field in Zone::FIELDS {
        let mut document = serde_json::to_value(Zone::default()).unwrap();
        let _value = document.as_object_mut().unwrap().remove(*field);
        let Err(BodyError::Invalid(errors)) =
            parse_writable::<Zone>(document.to_string().as_bytes())
        else {
            panic!("{field} may be left out");
        };
        assert_eq!(errors.len(), 1, "{field}");
        assert_eq!(errors[0].pointer.as_str(), format!("/{field}"));
        assert_eq!(errors[0].code, FieldErrorCode::MissingField);
    }
    // The key is not part of the document.
    let named = canonical(&Zone::default()).replacen('{', r#"{"domain":"example.com","#, 1);
    let Err(BodyError::Invalid(errors)) = parse_writable::<Zone>(named.as_bytes()) else {
        panic!("the document names its key");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, FieldErrorCode::UnknownField);
}

#[test]
fn a_sub_level_is_one_label() {
    for fine in ["w", "web", "a1", "www", &"a".repeat(63)] {
        assert_eq!(errors(&json!({"sub_level": fine})), [], "{fine}");
    }
    for (wrong, reason) in [
        ("", "it has 0 characters, 1 to 63 fit"),
        ("a.b", "it has a character other than a-z, 0-9 or '-'"),
        ("Web", "it has a character other than a-z, 0-9 or '-'"),
        ("*", "it has a character other than a-z, 0-9 or '-'"),
        ("-a", "it starts or ends with '-'"),
        ("xn--a", "it has '--' at positions 3 and 4"),
    ] {
        assert_eq!(
            errors(&json!({"sub_level": wrong})),
            [(
                "/sub_level".to_owned(),
                FieldErrorCode::InvalidValue,
                format!("{wrong:?} is not a label of a domain name: {reason}")
            )]
        );
    }
}

#[test]
fn the_site_base_leaves_room_for_names() {
    let with = |sub_level: Option<&str>| Zone {
        sub_level: sub_level.map(str::to_owned),
        ..Zone::default()
    };
    let long = "a".repeat(63);
    // 63 + 1 + 63 + 1 + 57 = 185; with "abc." 189, with "abcd." 190.
    let zone = domain(&format!("{long}.{long}.{}", "a".repeat(57)));
    assert_eq!(with(None).check_for(&zone), Ok(()));
    assert_eq!(with(Some("abc")).check_for(&zone), Ok(()));
    let error = with(Some("abcd")).check_for(&zone).unwrap_err();
    assert_eq!(error.pointer.as_str(), "/sub_level");
    assert_eq!(error.code, FieldErrorCode::InvalidValue);
    assert_eq!(
        error.detail,
        "with the domain it has 190 characters, at most 189 leave room for the names of sites"
    );
}

#[test]
fn the_lists_have_no_entry_twice() {
    assert_eq!(
        errors(&json!({
            "hosting_roles": ["user", "admin", "user"],
            "hosting_accounts": ["alice", "alice", "alice"],
            "reserved_names": ["vault", "wiki", "vault"],
        })),
        [
            (
                "/hosting_roles/2".to_owned(),
                FieldErrorCode::Duplicate,
                "\"user\" is already listed at /hosting_roles/0".to_owned()
            ),
            (
                "/hosting_accounts/1".to_owned(),
                FieldErrorCode::Duplicate,
                "\"alice\" is already listed at /hosting_accounts/0".to_owned()
            ),
            (
                "/hosting_accounts/2".to_owned(),
                FieldErrorCode::Duplicate,
                "\"alice\" is already listed at /hosting_accounts/0".to_owned()
            ),
            (
                "/reserved_names/2".to_owned(),
                FieldErrorCode::Duplicate,
                "\"vault\" is already listed at /reserved_names/0".to_owned()
            ),
        ]
    );
    assert_eq!(
        errors(&json!({"hosting_roles": ["root"]}))[0].0,
        "/hosting_roles/0"
    );
}

#[test]
fn entries_have_to_be_names() {
    let found = errors(&json!({
        "hosting_accounts": ["alice", "Bad Login"],
        "reserved_names": ["www", "ha", "Wiki"],
    }));
    let pointers: Vec<(&str, FieldErrorCode)> = found
        .iter()
        .map(|(pointer, code, _)| (pointer.as_str(), *code))
        .collect();
    assert_eq!(
        pointers,
        [
            ("/hosting_accounts/1", FieldErrorCode::InvalidValue),
            ("/reserved_names/1", FieldErrorCode::InvalidValue),
            ("/reserved_names/2", FieldErrorCode::InvalidValue),
        ]
    );
    assert!(
        found[0]
            .2
            .starts_with("\"Bad Login\" is not a login name: ")
    );
    assert_eq!(
        found[1].2,
        "\"ha\" is not a site name that can be reserved: subdomain is shorter than 3 characters"
    );
}

#[test]
fn the_lists_are_bounded() {
    let names = |count: usize| -> Vec<String> { (0..count).map(|i| format!("n{i:04}")).collect() };
    for field in ["hosting_accounts", "reserved_names"] {
        assert_eq!(errors(&json!({field: names(1000)})), [], "{field}");
        assert_eq!(
            errors(&json!({field: names(1001)})),
            [(
                format!("/{field}"),
                FieldErrorCode::TooMany,
                "1001 entries given, at most 1000 are allowed".to_owned()
            )]
        );
    }
}

#[test]
fn a_dns_provider_is_a_name() {
    for fine in ["a", "0", "example-dns", "example_dns", &"a".repeat(64)] {
        assert_eq!(errors(&json!({"dns_provider": fine})), [], "{fine}");
    }
    for wrong in ["", "-a", "_a", "A", "a b", "a.b", "a=b", &"a".repeat(65)] {
        let found = errors(&json!({"dns_provider": wrong}));
        assert_eq!(found.len(), 1, "{wrong:?}");
        assert_eq!(found[0].0, "/dns_provider");
        assert_eq!(found[0].1, FieldErrorCode::InvalidValue);
        // Somebody may have put the credential itself here.
        assert_eq!(
            found[0].2,
            "this is the name of a DNS provider in the deployment configuration, not a credential: 1 to 64 of a-z, 0-9, '-' and '_', a letter or digit first"
        );
    }
}
