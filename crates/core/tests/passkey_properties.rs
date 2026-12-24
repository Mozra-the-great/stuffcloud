//! Property tests of the pure rules of passkeys (A-04): ids, names, the relying party, the
//! transports and the last way to log in.

use proptest::prelude::*;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::passkey::{
    MAX_PASSKEY_NAME_CHARS, NoPasskeys, PASSKEY_ID_BYTES, PasskeyId, PasskeyName, RelyingParty,
    TRANSPORTS, keeps_a_login, known_transports,
};

proptest! {
    #[test]
    fn an_id_survives_its_text(bytes in any::<[u8; PASSKEY_ID_BYTES]>()) {
        let id = PasskeyId::from_bytes(bytes);
        let text = id.to_string();
        prop_assert_eq!(text.len(), 32);
        prop_assert_eq!(PasskeyId::parse(&text), Some(id));
    }

    #[test]
    fn a_text_that_is_an_id_is_the_only_form_of_it(text in "[0-9a-fA-F+_ ]{30,34}") {
        if let Some(id) = PasskeyId::parse(&text) {
            prop_assert_eq!(id.to_string(), text);
        }
    }

    #[test]
    fn an_accepted_name_is_what_was_typed(text in any::<String>()) {
        if let Ok(name) = PasskeyName::parse(&text) {
            prop_assert_eq!(name.as_str(), text.as_str());
            prop_assert!((1..=MAX_PASSKEY_NAME_CHARS).contains(&text.chars().count()));
            prop_assert_eq!(text.trim(), text.as_str());
            prop_assert!(!text.chars().any(char::is_control));
        }
    }

    #[test]
    fn plain_names_are_accepted(text in "[A-Za-z0-9äöüß]([A-Za-z0-9äöüß ]{0,62}[A-Za-z0-9])?") {
        prop_assert!(PasskeyName::parse(&text).is_ok());
    }

    /// Whatever the port: the id is the host, the origin the whole address.
    #[test]
    fn the_relying_party_of_a_name_with_https(
        host in "[a-z]([a-z0-9]{0,8})(\\.[a-z]([a-z0-9]{0,8})){0,3}",
        port in prop::option::of(1_u16..),
    ) {
        let address = port.map_or_else(
            || format!("https://{host}"),
            |port| format!("https://{host}:{port}"),
        );
        let origin = Origin::parse(address.as_bytes()).unwrap();
        let party = RelyingParty::of(&origin).unwrap();
        prop_assert_eq!(party.id(), host);
        prop_assert_eq!(party.origin(), origin.to_string());
    }

    #[test]
    fn no_ip_address_is_a_relying_party(bytes in any::<[u8; 4]>(), segments in any::<[u16; 8]>()) {
        let v4 = std::net::Ipv4Addr::from(bytes);
        let v6 = std::net::Ipv6Addr::from(segments);
        for address in [format!("https://{v4}"), format!("https://[{v6}]")] {
            if let Ok(origin) = Origin::parse(address.as_bytes()) {
                prop_assert_eq!(RelyingParty::of(&origin), Err(NoPasskeys::NotADomain));
            }
        }
    }

    #[test]
    fn only_known_transports_are_kept(named in prop::collection::vec("[a-z-]{0,10}|usb|nfc|ble", 0..20)) {
        let kept = known_transports(&named);
        for transport in TRANSPORTS {
            let wanted = usize::from(named.iter().any(|name| name == transport));
            prop_assert_eq!(kept.iter().filter(|name| **name == transport).count(), wanted);
        }
        prop_assert!(kept.len() <= TRANSPORTS.len());
    }

    #[test]
    fn an_account_is_locked_out_only_with_nothing_left(ways in any::<[bool; 3]>()) {
        let [password, passkey, identity] = ways;
        prop_assert_eq!(keeps_a_login(password, passkey, identity), ways.contains(&true));
    }
}
