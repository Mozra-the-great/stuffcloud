//! Feeds arbitrary bytes to everything that reads the answer of a passkey: the JSON documents of a
//! browser and, below them, the client data, the CBOR attestation object, the COSE key and the
//! authenticator data (`stuffcloud_core::passkey`, `stuffcloud_passkey`). The first byte chooses
//! the reader. Fails on a panic and when a verdict breaks a rule:
//!
//! - an accepted document has only bounded members, a name that parses and a token as ceremony, and
//!   its `Debug` shows neither the ceremony nor the signature;
//! - an accepted registration has client data of a registration with our challenge and our origin,
//!   the id the document names (1 to 1023 bytes), a key that stands in the attestation object as it
//!   is stored and that a login can read, authenticator data of our relying party with the person
//!   present and verified, and no backup state without eligibility; the same input gives the same
//!   verdict, and no verdict for another challenge or another address;
//! - nothing is accepted as the signature of a key the fuzzer does not have, whatever the counter
//!   and the handle say.
#![no_main]

use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use stuffcloud_core::body::parse_action;
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::passkey::{
    AssertionAnswer, AttestationAnswer, CHALLENGE_BYTES, MAX_CREDENTIAL_ID_BYTES, NewCredential,
    PasskeyAssertionRequest, PasskeyLoginOptionsRequest, PasskeyName, PasskeyRegistrationRequest,
    RelyingParty, SignedCredential, USER_HANDLE_BYTES,
};
use stuffcloud_core::token::Token;
use stuffcloud_passkey::{Handle, Known, Refusal, Verifier, decode, encode};

/// The challenge of the seeds.
const CHALLENGE: [u8; CHALLENGE_BYTES] = [0x42; CHALLENGE_BYTES];
/// The user handle of the seeds.
const HANDLE: [u8; USER_HANDLE_BYTES] = [0x07; USER_HANDLE_BYTES];
/// A valid key (the base point of P-256 in COSE), so its private key is 1: the seeds are signed
/// with keys made at random, and the fuzzer computes no signature.
const KEY: [u8; 77] = [
    0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20, 0x6b, 0x17, 0xd1, 0xf2, 0xe1, 0x2c,
    0x42, 0x47, 0xf8, 0xbc, 0xe6, 0xe5, 0x63, 0xa4, 0x40, 0xf2, 0x77, 0x03, 0x7d, 0x81, 0x2d, 0xeb,
    0x33, 0xa0, 0xf4, 0xa1, 0x39, 0x45, 0xd8, 0x98, 0xc2, 0x96, 0x22, 0x58, 0x20, 0x4f, 0xe3, 0x42,
    0xe2, 0xfe, 0x1a, 0x7f, 0x9b, 0x8e, 0xe7, 0xeb, 0x4a, 0x7c, 0x0f, 0x9e, 0x16, 0x2b, 0xce, 0x33,
    0x57, 0x6b, 0x31, 0x5e, 0xce, 0xcb, 0xb6, 0x40, 0x68, 0x37, 0xbf, 0x51, 0xf5,
];

/// Authenticator data of our relying party (the SHA-256 of `app.example.com`), the person present and
/// verified, counter 1.
const AUTHENTICATOR_DATA: [u8; 37] = [
    0x28, 0x05, 0x98, 0x29, 0xb1, 0x05, 0x1f, 0x04, 0xef, 0x03, 0x11, 0x90, 0x67, 0xc0, 0xce, 0x09,
    0xe0, 0x52, 0x77, 0x61, 0x28, 0x90, 0xf8, 0xe0, 0x87, 0x4f, 0x1d, 0x8e, 0xce, 0x1a, 0xe0, 0x34,
    0x05, 0x00, 0x00, 0x00, 0x01,
];

fn verifier(address: &str) -> Verifier {
    Verifier::new(&RelyingParty::of(&Origin::parse(address.as_bytes()).unwrap()).unwrap())
}

fn bounded(text: &str) {
    assert!((1..=32_768).contains(&text.len()));
    assert!(
        text.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    );
}

/// The JSON documents.
fn check_documents(bytes: &[u8]) {
    if let Ok(form) = parse_action::<PasskeyRegistrationRequest>(bytes) {
        assert!(Token::parse(form.ceremony.as_bytes()).is_ok());
        assert!(PasskeyName::parse(&form.name).is_ok());
        assert_eq!(form.credential.kind, "public-key");
        bounded(&form.credential.id);
        bounded(&form.credential.response.client_data_json);
        bounded(&form.credential.response.attestation_object);
        assert!(
            !format!("{form:?}").contains(&form.ceremony) || form.name.contains(&form.ceremony)
        );
        let _verdict =
            verifier("https://app.example.com").register(&CHALLENGE, &HANDLE, &form.credential);
    }
    if let Ok(form) = parse_action::<PasskeyAssertionRequest>(bytes) {
        assert!(Token::parse(form.ceremony.as_bytes()).is_ok());
        assert_eq!(form.credential.kind, "public-key");
        bounded(&form.credential.id);
        bounded(&form.credential.response.signature);
        assert_eq!(format!("{form:?}"), "PasskeyAssertionRequest { .. }");
        refuse_signature(&form.credential);
    }
    if let Ok(form) = parse_action::<PasskeyLoginOptionsRequest>(bytes)
        && let Some(challenge) = form.challenge
    {
        assert!(Token::parse(challenge.as_bytes()).is_ok());
    }
}

/// Splits off a part whose length is in the first two bytes.
fn part<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
    let Some((length, rest)) = bytes.split_first_chunk::<2>() else {
        return std::mem::take(bytes);
    };
    let length = usize::from(u16::from_be_bytes(*length)).min(rest.len());
    let (part, rest) = rest.split_at(length);
    *bytes = rest;
    part
}

/// The bytes inside a registration: the credential id, the client data, the attestation object.
fn check_registration(mut bytes: &[u8]) {
    let id = part(&mut bytes);
    let client_data = part(&mut bytes);
    let answer = NewCredential {
        id: encode(id),
        kind: "public-key".to_owned(),
        response: AttestationAnswer {
            client_data_json: encode(client_data),
            attestation_object: encode(bytes),
            transports: Vec::new(),
        },
    };
    let here = verifier("https://app.example.com");
    let verdict = here.register(&CHALLENGE, &HANDLE, &answer);
    assert_eq!(here.register(&CHALLENGE, &HANDLE, &answer), verdict);
    let Ok(made) = verdict else {
        return;
    };
    assert_eq!(made.credential_id, id);
    assert!((1..=MAX_CREDENTIAL_ID_BYTES).contains(&id.len()));
    assert!(!made.public_key.is_empty());
    assert!(
        bytes
            .windows(made.public_key.len())
            .any(|window| window == made.public_key)
    );
    check_stored_key(id, &made.public_key);
    assert!(made.backup_eligible || !made.backed_up);
    let client: Value = serde_json::from_slice(client_data).unwrap();
    assert_eq!(client["type"], "webauthn.create");
    assert_eq!(client["origin"], "https://app.example.com");
    assert_eq!(
        client["challenge"].as_str().and_then(decode).as_deref(),
        Some(&CHALLENGE[..])
    );
    assert_ne!(client["crossOrigin"], true);
    assert!(client["topOrigin"].is_null());
    assert!(
        here.register(&[0; CHALLENGE_BYTES], &HANDLE, &answer)
            .is_err()
    );
    assert!(
        verifier("https://example.com")
            .register(&CHALLENGE, &HANDLE, &answer)
            .is_err()
    );
}

/// A key that was registered is one a login checks: a wrong signature is refused as that, and not
/// because the key cannot be read.
fn check_stored_key(id: &[u8], key: &[u8]) {
    let client_data = format!(
        r#"{{"type":"webauthn.get","challenge":"{}","origin":"https://app.example.com"}}"#,
        encode(&CHALLENGE)
    );
    let answer = SignedCredential {
        id: encode(id),
        kind: "public-key".to_owned(),
        response: AssertionAnswer {
            client_data_json: encode(client_data.as_bytes()),
            authenticator_data: encode(&AUTHENTICATOR_DATA),
            // r = 1, s = 1
            signature: encode(&[0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01]),
            user_handle: None,
        },
    };
    let known = Known {
        credential_id: id.to_vec(),
        public_key: key.to_vec(),
        counter: 0,
        backup_eligible: false,
        user_handle: HANDLE.to_vec(),
    };
    assert_eq!(
        verifier("https://app.example.com").verify(&CHALLENGE, Handle::Optional, &answer, &known),
        Err(Refusal::Signature)
    );
}

/// No signature is accepted for a key nobody signed with.
fn refuse_signature(answer: &SignedCredential) {
    let here = verifier("https://app.example.com");
    let known = Known {
        credential_id: decode(&answer.id).unwrap_or_default(),
        public_key: KEY.to_vec(),
        counter: 0,
        backup_eligible: false,
        user_handle: HANDLE.to_vec(),
    };
    for backup_eligible in [false, true] {
        let known = Known {
            backup_eligible,
            ..known.clone()
        };
        for handle in [Handle::Required, Handle::Optional] {
            assert!(here.verify(&CHALLENGE, handle, answer, &known).is_err());
        }
    }
}

/// The bytes inside a signature: the credential id, the client data, the authenticator data, the
/// user handle and the signature.
fn check_signature(mut bytes: &[u8]) {
    let id = part(&mut bytes);
    let client_data = part(&mut bytes);
    let authenticator_data = part(&mut bytes);
    let user_handle = part(&mut bytes);
    refuse_signature(&SignedCredential {
        id: encode(id),
        kind: "public-key".to_owned(),
        response: AssertionAnswer {
            client_data_json: encode(client_data),
            authenticator_data: encode(authenticator_data),
            signature: encode(bytes),
            user_handle: (!user_handle.is_empty()).then(|| encode(user_handle)),
        },
    });
}

fuzz_target!(|data: &[u8]| {
    match data.split_first() {
        Some((0, rest)) => check_registration(rest),
        Some((1, rest)) => check_signature(rest),
        Some(_) => check_documents(data),
        None => {}
    }
});
