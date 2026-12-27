//! Property tests of what `edge` reads (H-19, ADR 0060): the address of a site, the form and the pass; and of the password an owner
//! may set (ADR 0063); and of the form and the ids of a text that can be read once (ADR 0074).

use std::fmt::Write as _;

use proptest::prelude::*;
use stuffcloud_core::account::{MAX_PASSWORD_BYTES, normalize_password};
use stuffcloud_core::body::parse_action;
use stuffcloud_core::client_ip::{canonical, line_of, named_client, network_of};
use stuffcloud_core::csrf::{Origin, Scheme};
use stuffcloud_core::password_form::password_of;
use stuffcloud_core::read_once::{ReadId, is_confirmed};
use stuffcloud_core::site_address::SiteAddress;
use stuffcloud_core::site_pass::{PASS_SECONDS, PassKey, PasswordVersion, is_valid, issue};
use stuffcloud_core::site_request::{
    MIN_SITE_PASSWORD_CHARS, SitePasswordRequest, site_password_errors,
};
use stuffcloud_core::token::Token;

fn host() -> impl Strategy<Value = String> {
    "[a-z0-9]{1,8}(\\.[a-z][a-z0-9]{0,8}){1,3}"
}

proptest! {
    /// An id has one name, and no other text is one.
    #[test]
    fn an_id_of_a_text_and_its_name_belong_together(bytes in any::<[u8; 16]>(), other in "[0-9a-fA-F+./]{0,34}") {
        let id = ReadId::from_bytes(bytes);
        prop_assert_eq!(id.to_bytes(), bytes);
        prop_assert_eq!(ReadId::parse(&id.name()), Ok(id));
        prop_assert!(ReadId::parse(id.name().get(1..).unwrap()).is_err());
        if let Ok(parsed) = ReadId::parse(&other) {
            prop_assert_eq!(parsed.name(), other);
        }
    }

    /// Nothing but the form of our page reads a text.
    #[test]
    fn only_one_body_confirms(body in prop::collection::vec(any::<u8>(), 0..12), at in 0_usize..9, byte in any::<u8>()) {
        prop_assert_eq!(is_confirmed(&body), body == b"read=once");
        let mut near = b"read=once".to_vec();
        near[at] = byte;
        prop_assert_eq!(is_confirmed(&near), near == b"read=once");
    }

    #[test]
    fn an_address_has_exactly_one_origin(
        host in host(),
        other in host(),
        port in prop::option::of(1_u16..),
        https in any::<bool>(),
    ) {
        let text = port.map_or_else(|| host.clone(), |port| format!("{host}:{port}"));
        let address = SiteAddress::parse(&[text.as_bytes()]).unwrap();
        prop_assert_eq!(address.host(), &host);
        let scheme = if https { Scheme::Https } else { Scheme::Http };
        let name = if https { "https" } else { "http" };
        let origin = |of: &str| Origin::parse(format!("{name}://{of}").as_bytes()).unwrap();
        prop_assert!(address.is_origin(scheme, &origin(&text)));
        prop_assert_eq!(
            address.is_origin(scheme, &origin(&other)),
            other == host && port.is_none_or(|port| port == scheme.default_port())
        );
    }

    #[test]
    fn an_address_is_never_repaired(text in "\\PC{0,30}") {
        if let Some(address) = SiteAddress::parse(&[text.as_bytes()]) {
            prop_assert!(text.starts_with(address.host()));
            prop_assert!(!address.host().contains(|c: char| c.is_uppercase() || c.is_whitespace()));
        }
    }

    #[test]
    fn a_password_comes_back_from_its_form(password in "\\PC{1,40}") {
        let mut form = "password=".to_owned();
        for byte in password.bytes() {
            write!(form, "%{byte:02x}").unwrap();
        }
        let read = password_of(form.as_bytes());
        prop_assert_eq!(read, Some(password));
    }

    /// Whatever an owner may set can be typed into the form of `edge`, which reads 4 KiB at most, and a bad one is never let through.
    #[test]
    fn a_password_that_is_accepted_opens_the_site(
        password in prop_oneof!["\\PC{0,300}", "[\\x00-\\x7f]{0,20}", "(\u{fdfa}|a|\u{1f345}){0,300}"],
    ) {
        let document = serde_json::json!({ "password": &password }).to_string();
        let accepted = parse_action::<SitePasswordRequest>(document.as_bytes()).is_ok();
        prop_assert_eq!(accepted, site_password_errors(&password, false).is_empty());
        let characters = normalize_password(&password).chars().count();
        if accepted {
            prop_assert!((MIN_SITE_PASSWORD_CHARS..=256).contains(&characters));
            prop_assert!(!password.contains(char::is_control));
            let mut form = "password=".to_owned();
            for byte in password.bytes() {
                write!(form, "%{byte:02x}").unwrap();
            }
            prop_assert!(form.len() <= 4096);
            prop_assert_eq!(password_of(form.as_bytes()), Some(password));
        }
    }

    #[test]
    fn a_form_gives_a_password_of_a_possible_length(body in prop::collection::vec(any::<u8>(), 0..60)) {
        let mut form = b"password=".to_vec();
        form.extend(body);
        if let Some(password) = password_of(&form) {
            prop_assert!((1..=MAX_PASSWORD_BYTES).contains(&password.len()));
        }
    }

    #[test]
    fn a_client_is_one_address(address in any::<std::net::IpAddr>(), other in any::<std::net::IpAddr>()) {
        let (one, two) = (address.to_string(), other.to_string());
        prop_assert_eq!(named_client(&[one.as_bytes()]), Some(canonical(address)));
        prop_assert_eq!(named_client(&[one.as_bytes(), two.as_bytes()]), None);
        prop_assert_eq!(named_client(&[format!("{one}, {two}").as_bytes()]), None);
        let line = line_of(address);
        prop_assert_eq!(line, line_of(line));
        prop_assert_eq!(line, line_of(canonical(address)));
        // Each step holds the one before.
        let network = network_of(address);
        prop_assert_eq!(network, network_of(line));
        prop_assert_eq!(network, network_of(network));
    }

    #[test]
    fn a_pass_counts_only_for_what_it_was_made_for(
        key in any::<[u8; 32]>(),
        version in any::<[u8; 16]>(),
        host in host(),
        now in 0_i64..1 << 40,
        later in 0_i64..200_000,
        flip in 0_usize..32,
        bit in 0_u8..8,
    ) {
        let keys = [PassKey::new(key)];
        let version = PasswordVersion(version);
        let pass = issue(&keys[0], &host, &version, now);
        let hex = pass.to_hex();
        let counts = |host: &str, version, now| is_valid(&keys, hex.as_bytes(), host, version, now);
        prop_assert_eq!(counts(&host, &version, now.saturating_add(later)), later < i64::from(PASS_SECONDS));
        // Every single bit matters, also those of the time.
        let mut bytes = *pass.as_bytes();
        bytes[flip] ^= 1 << bit;
        let changed = Token::from_bytes(bytes).to_hex();
        prop_assert!(!is_valid(&keys, changed.as_bytes(), &host, &version, now));
        let mut other = version;
        other.0[flip % 16] ^= 1 << bit;
        prop_assert!(!counts(&host, &other, now));
        prop_assert!(!counts(&host.replacen('.', "", 1), &version, now));
    }
}
