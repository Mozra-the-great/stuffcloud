//! Property tests of the write-only secrets (#152): the key file, the encryption and its binding
//! to a place, and the secret field. Every key and secret here is generated or a repeated byte.

use std::fmt::Write as _;

use proptest::prelude::*;
use serde_json::{Value, json};
use stuffcloud_core::body::{canonical, parse_writable};
use stuffcloud_core::keyring::{
    KEY_BYTES, KeyFileError, Keyring, LineProblem, MAX_KEYS, NONCE_BYTES, OpenError, PADDED_BLOCK,
    Place, associated_data, is_key_id, key_line,
};
use stuffcloud_core::secret::{
    MAX_SECRET_LEN, SECRET_SHAPE_MESSAGE, Secret, SecretField, bound_values, changed_binding,
};
use stuffcloud_core::smtp::Smtp;

fn key_id() -> impl Strategy<Value = String> {
    "[a-z0-9-]{1,32}"
}

/// 32 bytes that are not all zero.
fn key_bytes() -> impl Strategy<Value = [u8; KEY_BYTES]> {
    any::<[u8; KEY_BYTES]>().prop_filter("a placeholder", |bytes| bytes.iter().any(|b| *b != 0))
}

/// Keys with different ids and different bytes, in the order of the file.
fn keys(most: usize) -> impl Strategy<Value = Vec<(String, [u8; KEY_BYTES])>> {
    prop::collection::btree_map(key_id(), key_bytes(), 1..=most)
        .prop_filter("the same key twice", |keys| {
            let distinct: std::collections::BTreeSet<_> = keys.values().collect();
            distinct.len() == keys.len()
        })
        .prop_map(|keys| keys.into_iter().collect::<Vec<_>>())
        .prop_shuffle()
}

fn file(keys: &[(String, [u8; KEY_BYTES])]) -> String {
    let mut text = String::new();
    for (id, bytes) in keys {
        if let Some(line) = key_line(id, bytes) {
            text.push_str(&line);
        }
        text.push('\n');
    }
    text
}

/// Parts of a place, from few letters so that shifted boundaries are common.
fn part() -> impl Strategy<Value = String> {
    "[ab/:]{0,4}"
}

fn storable() -> impl Strategy<Value = String> {
    "\\PC{1,64}"
}

fn place([kind, key, field, bound]: &[String; 4]) -> Place<'_> {
    Place {
        kind,
        key,
        field,
        bound,
    }
}

proptest! {
    #[test]
    fn a_written_key_file_reads_back(keys in keys(MAX_KEYS)) {
        let ring = Keyring::parse(&file(&keys)).unwrap();
        let ids: Vec<&str> = keys.iter().map(|(id, _)| id.as_str()).collect();
        prop_assert_eq!(ring.active_id(), ids[0]);
        prop_assert_eq!(ring.ids().collect::<Vec<_>>(), ids);
    }

    /// Whatever the text is: no panic, valid distinct ids, and an error without a piece of it.
    #[test]
    fn any_text_is_a_key_file_or_a_fixed_error(text in "(\\PC|\n|\r|:|=|[a-zA-Z0-9+/]){0,200}") {
        match Keyring::parse(&text) {
            Ok(ring) => {
                let ids: std::collections::BTreeSet<&str> = ring.ids().collect();
                prop_assert_eq!(ids.len(), ring.ids().count());
                prop_assert!(ids.iter().all(|id| is_key_id(id)));
            }
            Err(KeyFileError::Line { number, .. }) => {
                prop_assert!((1..=text.lines().count()).contains(&number));
            }
            Err(error) => prop_assert_eq!(error, KeyFileError::Empty),
        }
    }

    /// A canary in a wrong line never appears in the message or its `Debug` form.
    #[test]
    fn an_error_never_repeats_the_line(canary in "[A-Z]{8,60}", before in "[a-z]{0,8}", colon in any::<bool>()) {
        let line = format!("{before}{}{canary}", if colon { ":" } else { "" });
        let error = Keyring::parse(&line).unwrap_err();
        let output = format!("{error} {error:?}");
        prop_assert!(!output.contains(&canary));
    }

    #[test]
    fn a_changed_key_line_is_refused_or_another_key(id in "[a-z]{1,4}", bytes in key_bytes(), at in 0_usize..44, step in 1_u8..95) {
        let line = key_line(&id, &bytes).unwrap();
        let (_, encoded) = line.split_once(':').unwrap();
        let mut changed = encoded.to_owned();
        // Any other printable character, never the same one: a test that rejects some of its cases gives up
        // when there are many of them, as in the nightly run (#372).
        let to = (encoded.as_bytes()[at].wrapping_sub(b' ').wrapping_add(step) % 95).wrapping_add(b' ');
        changed.replace_range(at..=at, char::from(to).encode_utf8(&mut [0; 4]));
        let both = format!("{}\nother:{changed}", *line);
        // Either no key at all or a different one: two texts never mean the same key.
        match Keyring::parse(&both) {
            Ok(ring) => prop_assert_eq!(ring.ids().count(), 2),
            Err(error) => {
                let KeyFileError::Line { number: 2, problem } = error else {
                    return Err(TestCaseError::fail(format!("{error:?}")));
                };
                prop_assert!(problem != LineProblem::DuplicateKey, "{:?}", problem);
            }
        }
    }

    #[test]
    fn what_is_sealed_opens_with_any_file_that_has_the_key(
        keys in keys(5), nonce in any::<[u8; NONCE_BYTES]>(), text in storable(),
        kind in part(), key in part(), field in part(), bound in part(), rotate in any::<prop::sample::Index>(),
    ) {
        let place = Place { kind: &kind, key: &key, field: &field, bound: &bound };
        let secret = Secret::new(text.clone());
        let sealed = Keyring::parse(&file(&keys)).unwrap().seal_with_nonce(nonce, &place, &secret).unwrap();
        prop_assert_eq!(&sealed.key_id, &keys[0].0);
        let ciphertext = &sealed.ciphertext;
        // The length says only in which block the text ends.
        let padded = ciphertext.len().checked_sub(16).unwrap();
        prop_assert!(padded.is_multiple_of(PADDED_BLOCK) && padded > text.len());
        prop_assert!(padded.abs_diff(text.len()) <= PADDED_BLOCK);
        // The same keys in another order: another active key, the same answer.
        let mut rotated = keys.clone();
        rotated.rotate_left(rotate.index(keys.len()));
        prop_assert_eq!(Keyring::parse(&file(&rotated)).unwrap().open(&place, &sealed), Ok(secret));
        // Without the key: never a text.
        if let Some(rest) = keys.get(1..).filter(|rest| !rest.is_empty()) {
            prop_assert_eq!(Keyring::parse(&file(rest)).unwrap().open(&place, &sealed), Err(OpenError::UnknownKey));
        }
    }

    /// The associated data tells every two places apart, also when their parts put together are
    /// the same text; so a moved ciphertext does not open.
    #[test]
    fn a_moved_ciphertext_does_not_open(
        a in [part(), part(), part(), part()], b in [part(), part(), part(), part()], text in storable(),
        bytes in key_bytes(), nonce in any::<[u8; NONCE_BYTES]>(),
    ) {
        let same = a == b;
        prop_assert_eq!(associated_data(&place(&a), "k") == associated_data(&place(&b), "k"), same);
        let ring = Keyring::parse(&key_line("k", &bytes).unwrap()).unwrap();
        let sealed = ring.seal_with_nonce(nonce, &place(&a), &Secret::new(text.clone())).unwrap();
        let expected = if same { Ok(Secret::new(text)) } else { Err(OpenError::Refused) };
        prop_assert_eq!(ring.open(&place(&b), &sealed), expected);
    }

    /// The rule of a write and what is authenticated agree: two servers have the same text exactly
    /// when the rule finds no change.
    #[test]
    fn the_bound_values_differ_exactly_when_the_rule_finds_a_change(
        a in (part(), 0_u16..3, part()), b in (part(), 0_u16..3, part()),
    ) {
        const BINDING: [&str; 2] = ["host", "port"];
        let body = |(host, port, from): &(String, u16, String)| json!({"host": host, "port": port, "from": from}).to_string();
        let (a, b) = (body(&a), body(&b));
        let same = bound_values(&a, &BINDING) == bound_values(&b, &BINDING);
        prop_assert_eq!(same, changed_binding(&a, &b, &BINDING).is_empty());
    }

    /// Whatever is in the row: never a panic, and always a list with one entry for each field.
    #[test]
    fn any_body_has_bound_values(body in "(\\PC|[{}\\[\\]\":,]|\"host\"){0,60}") {
        let list: Vec<Vec<Value>> = serde_json::from_str(&bound_values(&body, &["host", "port"])).unwrap();
        prop_assert_eq!(list.len(), 2);
        prop_assert!(list.iter().zip(["host", "port"]).all(|(entry, name)| entry[0] == name && entry.len() <= 2));
    }

    #[test]
    fn any_flipped_bit_is_noticed(text in storable(), bytes in key_bytes(), at in any::<prop::sample::Index>(), bit in 0_u8..8) {
        let place = Place { kind: "settings", key: "smtp", field: "password", bound: "[]" };
        let ring = Keyring::parse(&key_line("k", &bytes).unwrap()).unwrap();
        let mut sealed = ring.seal_with_nonce([5; NONCE_BYTES], &place, &Secret::new(text)).unwrap();
        let index = at.index(sealed.ciphertext.len());
        sealed.ciphertext[index] ^= 1 << bit;
        prop_assert_eq!(ring.open(&place, &sealed), Err(OpenError::Refused));
    }

    /// A value is accepted exactly when it can be stored, and never comes back.
    #[test]
    fn a_value_in_the_smtp_group_never_comes_back(noise in "(\\PC|[\n\t\0]){0,40}", long in prop::sample::select(vec![0_usize, 900, MAX_SECRET_LEN])) {
        let text = format!("CANARY{noise}{}", "x".repeat(long));
        let document = json!({
            "host": "smtp.example.com", "port": 587, "security": "starttls", "username": "u",
            "password": {"value": text}, "from": "noreply@example.com", "from_name": null
        }).to_string();
        let storable = text.len() <= MAX_SECRET_LEN && !text.chars().any(char::is_control);
        let output = match parse_writable::<Smtp>(document.as_bytes()) {
            Ok(smtp) => {
                prop_assert!(storable);
                prop_assert_eq!(smtp.password.as_ref(), Some(&SecretField::Value(Secret::new(text))));
                let body: Value = serde_json::from_str(&canonical(&smtp)).unwrap();
                prop_assert_eq!(&body["password"], &json!({"stored": true}));
                format!("{smtp:?} {body}")
            }
            Err(error) => {
                prop_assert!(!storable);
                format!("{error:?}")
            }
        };
        prop_assert!(!output.contains("CANARY"), "{}", output);
    }

    /// Any other shape is refused with the one fixed sentence.
    #[test]
    fn any_other_object_is_no_secret_field(name in "[a-z]{0,8}", text in "\\PC{0,20}") {
        prop_assume!(name != "ref" && name != "value");
        let error = serde_json::from_value::<SecretField>(json!({name: text})).unwrap_err();
        prop_assert_eq!(error.to_string(), SECRET_SHAPE_MESSAGE);
    }
}

/// The format of what is stored, computed by an independent implementation (written from
/// draft-irtf-cfrg-xchacha-03 and RFC 8439): a change of the cipher, the associated data or the
/// key file would make every stored secret unreadable, so it must not happen unnoticed.
#[test]
fn the_ciphertext_is_the_documented_format() {
    let ring = Keyring::parse(&key_line("k1", &[7; KEY_BYTES]).unwrap()).unwrap();
    let mut nonce = [0_u8; NONCE_BYTES];
    for (byte, value) in nonce.iter_mut().zip(0..) {
        *byte = value;
    }
    let place = Place {
        kind: "settings",
        key: "smtp",
        field: "password",
        bound: r#"[["host","smtp.example.com"],["port",587],["security","starttls"]]"#,
    };
    let secret = Secret::new("an artificial secret".to_owned());
    let sealed = ring.seal_with_nonce(nonce, &place, &secret).unwrap();
    let mut hex = String::new();
    for byte in &sealed.ciphertext {
        write!(hex, "{byte:02x}").unwrap();
    }
    assert_eq!(
        hex,
        concat!(
            "c9798be4886832c34ca4e8268ac2dcc93ca45d6394f73771f31db7819acc9497033e8f6cf5945ef016e1347d",
            "37acf0fcfe774bcc847000dad800affdaa81ca998aa1c50efde0564a50ed1f0c7a642aad2c2e94d7b4ebe463",
            "e68e57b6dd04b75aa6591167725dd77466838d2a7171b368bbb1396e0683fea647a2dcb54243ada522dde391",
            "59be6af77ea63f03e18b787716a16ce4b521ad44650b60f682a96c4125d8e4b3a94f3387f200a4272666db65",
            "eb134dafc2dac75eb19eb812b3e69b0c7599b751b1b0ab1af548758b4192654a1936891b16c97d7ab6b2544b",
            "c2156fcc5e0089cb408acb7d2fd771c8e85eb56300c8522aa96f4ed6e614556a49516809aecd952642be7858",
            "fac0199faa22bb06",
        )
    );
}
