//! Unit tests of [`super`].

use super::*;
use crate::body::{BodyError, parse_action, parse_writable};
use serde_json::{Value, json};

const TOKEN: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

fn origin(text: &str) -> Origin {
    Origin::parse(text.as_bytes()).unwrap()
}

fn party(text: &str) -> Result<(String, String), NoPasskeys> {
    RelyingParty::of(&origin(text)).map(|party| (party.id().to_owned(), party.origin().to_owned()))
}

/// The pointers and messages of the field errors of an invalid document.
fn errors<T: Action + fmt::Debug>(document: &Value) -> Vec<String> {
    match parse_action::<T>(document.to_string().as_bytes()) {
        Err(BodyError::Invalid(errors)) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("{other:?}"),
    }
}

fn registration() -> Value {
    json!({
        "ceremony": TOKEN,
        "name": "Phone",
        "credential": {
            "id": "AQID",
            "rawId": "AQID",
            "type": "public-key",
            "clientExtensionResults": {},
            "response": {
                "clientDataJSON": "e30",
                "attestationObject": "oA",
                "transports": ["internal"],
                "publicKeyAlgorithm": -7,
            },
        },
    })
}

fn assertion() -> Value {
    json!({
        "ceremony": TOKEN,
        "credential": {
            "id": "AQID",
            "type": "public-key",
            "authenticatorAttachment": "platform",
            "response": {
                "clientDataJSON": "e30",
                "authenticatorData": "AA",
                "signature": "AA",
                "userHandle": "AA",
            },
        },
    })
}

#[test]
fn the_numbers_of_the_design() {
    assert_eq!(CEREMONY_TTL_MS, 300_000);
    assert_eq!(MAX_PASSKEYS_PER_ACCOUNT, 20);
    assert_eq!(CHALLENGE_BYTES, 32);
    assert_eq!(USER_HANDLE_BYTES, 64);
    assert_eq!(MAX_CREDENTIAL_ID_BYTES, 1023);
    // The text bounds are those of the byte bounds: 4 characters for 3 bytes, no padding.
    assert_eq!(MAX_ID_TEXT, MAX_CREDENTIAL_ID_BYTES.div_ceil(3) * 4);
    assert_eq!(MAX_USER_HANDLE_TEXT, (USER_HANDLE_BYTES * 4).div_ceil(3));
}

#[test]
fn the_relying_party_is_the_host_and_the_exact_origin() {
    assert_eq!(
        party("https://App.Example.com"),
        Ok((
            "app.example.com".to_owned(),
            "https://app.example.com".to_owned()
        ))
    );
    assert_eq!(
        party("https://app.example.com:8443"),
        Ok((
            "app.example.com".to_owned(),
            "https://app.example.com:8443".to_owned()
        ))
    );
    for local in ["http://localhost:8080", "http://stuff.localhost"] {
        assert_eq!(party(local).unwrap().1, local);
    }
    // A single label is a name too.
    assert_eq!(party("https://stuff").unwrap().0, "stuff");
    // Digits elsewhere, and a last label that only looks a little like a number.
    for name in ["https://10.example", "https://a.0xyz", "https://a.1b"] {
        assert!(party(name).is_ok(), "{name}");
    }
}

#[test]
fn an_address_without_a_domain_or_a_secure_context_has_no_passkeys() {
    for address in [
        "https://192.0.2.1",
        "https://127.1",
        "https://1.0x7f",
        "https://0x7f000001",
        "https://a.0x",
        "https://[2001:db8::1]",
        "http://127.0.0.1:8080",
        "https://app.example.com.",
        "https://app..example.com",
    ] {
        assert_eq!(party(address), Err(NoPasskeys::NotADomain), "{address}");
    }
    for address in [
        "http://app.example.com",
        "http://localhost.example.com",
        "http://notlocalhost",
    ] {
        assert_eq!(party(address), Err(NoPasskeys::NotSecure), "{address}");
    }
    assert_eq!(
        NoPasskeys::NotADomain.to_string(),
        "passkeys need an app address with a domain name, not an IP address"
    );
    assert_eq!(
        NoPasskeys::NotSecure.to_string(),
        "passkeys need an app address with https:// (http:// works only on localhost)"
    );
}

#[test]
fn an_id_is_32_lowercase_hexadecimal_digits() {
    let id = PasskeyId::from_bytes([
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
    ]);
    let text = "00010203040506070809aabbccddeeff";
    assert_eq!(id.to_string(), text);
    assert_eq!(PasskeyId::parse(text), Some(id));
    for bad in [
        "",
        "00010203040506070809aabbccddeef",
        "00010203040506070809aabbccddeeff0",
        "00010203040506070809AABBCCDDEEFF",
        "+0010203040506070809aabbccddeeff",
        "g0010203040506070809aabbccddeeff",
    ] {
        assert_eq!(PasskeyId::parse(bad), None, "{bad}");
    }
}

#[test]
fn a_name_has_1_to_64_visible_characters() {
    let longest = "\u{e9}".repeat(MAX_PASSKEY_NAME_CHARS);
    for good in ["a", "Blue key", "Anna's \u{1f511}", longest.as_str()] {
        assert_eq!(PasskeyName::parse(good).unwrap().as_str(), good);
    }
    let long = "a".repeat(MAX_PASSKEY_NAME_CHARS + 1);
    for (bad, error) in [
        ("", PasskeyNameError::Length),
        (long.as_str(), PasskeyNameError::Length),
        (" a", PasskeyNameError::Edges),
        ("a\t", PasskeyNameError::Edges),
        ("a\nb", PasskeyNameError::Character),
        ("a\u{202e}b", PasskeyNameError::Character),
    ] {
        assert_eq!(PasskeyName::parse(bad), Err(error), "{bad:?}");
    }
    assert_eq!(
        PasskeyNameError::Length.to_string(),
        "the name must have 1 to 64 characters"
    );
    assert_eq!(
        PasskeyNameError::Edges.to_string(),
        "the name must not start or end with white space"
    );
    assert_eq!(
        PasskeyNameError::Character.to_string(),
        "the name has a control or invisible formatting character"
    );
}

#[test]
fn a_login_is_kept_by_a_password_or_a_usable_passkey() {
    assert!(!keeps_a_login(false, false, false));
    assert!(keeps_a_login(true, false, false));
    assert!(keeps_a_login(false, true, false));
    assert!(keeps_a_login(false, false, true));
    assert!(keeps_a_login(true, true, true));
}

#[test]
fn only_known_transports_are_kept_once_and_in_order() {
    let named = ["usb", "telepathy", "internal", "usb", "USB"].map(str::to_owned);
    assert_eq!(known_transports(&named), ["internal", "usb"]);
    assert_eq!(known_transports(&TRANSPORTS.map(str::to_owned)), TRANSPORTS);
    assert!(known_transports(&[]).is_empty(), "nothing in, nothing out");
}

#[test]
fn the_resource_has_one_writable_field() {
    let spec: PasskeySpec =
        parse_writable(br#"{"name":"Phone","meta":{"created_at":"x"}}"#).unwrap();
    assert_eq!(spec.name, "Phone");
    let Err(BodyError::Invalid(errors)) = parse_writable::<PasskeySpec>(br#"{"name":""}"#) else {
        panic!("an empty name is invalid");
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].pointer.as_str(), "/name");
    assert_eq!(errors[0].code, FieldErrorCode::InvalidValue);
    assert_eq!(errors[0].detail, "the name must have 1 to 64 characters");
}

#[test]
fn the_documents_of_a_browser_are_accepted() {
    let form: PasskeyRegistrationRequest =
        parse_action(registration().to_string().as_bytes()).unwrap();
    assert_eq!(form.name, "Phone");
    assert_eq!(form.credential.response.transports, ["internal"]);
    let form: PasskeyAssertionRequest = parse_action(assertion().to_string().as_bytes()).unwrap();
    assert_eq!(form.credential.response.user_handle.as_deref(), Some("AA"));
    // Transports and the user handle may be missing.
    let mut document = registration();
    let _removed = document["credential"]["response"]
        .as_object_mut()
        .unwrap()
        .remove("transports");
    let form: PasskeyRegistrationRequest = parse_action(document.to_string().as_bytes()).unwrap();
    assert!(
        form.credential.response.transports.is_empty(),
        "no transports are fine"
    );
    let mut document = assertion();
    document["credential"]["response"]["userHandle"] = Value::Null;
    let form: PasskeyAssertionRequest = parse_action(document.to_string().as_bytes()).unwrap();
    assert_eq!(form.credential.response.user_handle, None);
    let form: PasskeyLoginOptionsRequest = parse_action(b"{}").unwrap();
    assert_eq!(form.challenge, None);
    let form: PasskeyLoginOptionsRequest =
        parse_action(json!({"challenge": TOKEN}).to_string().as_bytes()).unwrap();
    assert_eq!(form.challenge.as_deref(), Some(TOKEN));
}

#[test]
fn every_member_is_bounded_on_both_sides() {
    fn check<T: Action + fmt::Debug>(document: &Value, path: &[&str], pointer: &str, max: usize) {
        let with = |text: &str| {
            let mut changed = document.clone();
            let mut at = &mut changed;
            for name in path {
                at = &mut at[*name];
            }
            *at = Value::from(text);
            changed
        };
        let longest = with(&"A".repeat(max));
        assert!(
            parse_action::<T>(longest.to_string().as_bytes()).is_ok(),
            "{pointer}"
        );
        for bad in ["", "A+", "A/", "A=", "A A", &"A".repeat(max + 1)] {
            let found = errors::<T>(&with(bad));
            assert_eq!(found.len(), 1, "{pointer} {bad:.9}");
            assert!(found[0].contains(pointer), "{}", found[0]);
            assert!(
                found[0].contains(&format!(
                    "must be 1 to {max} characters of unpadded base64url"
                )),
                "{}",
                found[0]
            );
        }
    }
    let new = registration();
    let signed = assertion();
    check::<PasskeyRegistrationRequest>(&new, &["credential", "id"], "/credential/id", MAX_ID_TEXT);
    check::<PasskeyAssertionRequest>(
        &signed,
        &["credential", "id"],
        "/credential/id",
        MAX_ID_TEXT,
    );
    for (name, max) in [
        ("clientDataJSON", MAX_CLIENT_DATA_TEXT),
        ("attestationObject", MAX_ATTESTATION_TEXT),
    ] {
        check::<PasskeyRegistrationRequest>(
            &new,
            &["credential", "response", name],
            &format!("/credential/response/{name}"),
            max,
        );
    }
    for (name, max) in [
        ("clientDataJSON", MAX_CLIENT_DATA_TEXT),
        ("authenticatorData", MAX_ASSERTION_TEXT),
        ("signature", MAX_ASSERTION_TEXT),
        ("userHandle", MAX_USER_HANDLE_TEXT),
    ] {
        check::<PasskeyAssertionRequest>(
            &signed,
            &["credential", "response", name],
            &format!("/credential/response/{name}"),
            max,
        );
    }
}

#[test]
fn every_other_rule_names_its_member() {
    let mut document = registration();
    document["ceremony"] = Value::from("short");
    document["name"] = Value::from(" x");
    document["credential"]["type"] = Value::from("password");
    let found = errors::<PasskeyRegistrationRequest>(&document);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].contains("/ceremony"));
    assert!(found[1].contains("/name"));
    assert!(found[2].contains("/credential/type"));
    assert!(found[2].contains("must be \"public-key\""));

    let mut document = assertion();
    document["ceremony"] = Value::from("short");
    document["credential"]["type"] = Value::from("");
    let found = errors::<PasskeyAssertionRequest>(&document);
    assert_eq!(found.len(), 2, "{found:?}");

    let found = errors::<PasskeyLoginOptionsRequest>(&json!({"challenge": "x"}));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/challenge"));

    let mut document = registration();
    document["credential"]["response"]["transports"] = json!(vec!["usb"; MAX_TRANSPORTS]);
    assert!(parse_action::<PasskeyRegistrationRequest>(document.to_string().as_bytes()).is_ok());
    document["credential"]["response"]["transports"] = json!(vec!["usb"; MAX_TRANSPORTS + 1]);
    let found = errors::<PasskeyRegistrationRequest>(&document);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("must have at most 16 entries"));
}

#[test]
fn the_debug_output_of_the_requests_shows_no_secret() {
    let form: PasskeyAssertionRequest = parse_action(assertion().to_string().as_bytes()).unwrap();
    assert_eq!(format!("{form:?}"), "PasskeyAssertionRequest { .. }");
    assert_eq!(
        format!("{:?}", form.credential.response),
        "AssertionAnswer { .. }"
    );
    let form: PasskeyRegistrationRequest =
        parse_action(registration().to_string().as_bytes()).unwrap();
    assert_eq!(
        format!("{form:?}"),
        "PasskeyRegistrationRequest { name: \"Phone\", .. }"
    );
    let form = PasskeyLoginOptionsRequest {
        challenge: Some(TOKEN.to_owned()),
    };
    assert_eq!(format!("{form:?}"), "PasskeyLoginOptionsRequest { .. }");
}
