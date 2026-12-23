//! Real ceremonies of a software authenticator against the verifier: the good ones pass, and each
//! rule refuses the ceremony that breaks it with its own reason.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

mod authenticator;
mod strict;
mod vectors;

use authenticator::{Authenticator, BE, BS, Key, UP, UV, b64, random, unb64};
use proptest::prelude::*;
use serde_json::{Value, json};
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::passkey::{NewCredential, RelyingParty, SignedCredential};
use stuffcloud_passkey::{
    ALGORITHMS, Handle, Known, Refusal, Registered, Signed, Verifier, decode, encode,
};

const APP: &str = "https://app.example.com";

fn verifier_of(address: &str) -> Verifier {
    let origin = Origin::parse(address.as_bytes()).unwrap();
    Verifier::new(&RelyingParty::of(&origin).unwrap())
}

fn verifier() -> Verifier {
    verifier_of(APP)
}

fn creation(challenge: &[u8; 32], handle: &[u8; 64]) -> Value {
    json!({
        "challenge": b64(challenge),
        "rp": {"id": "app.example.com"},
        "user": {"id": b64(handle)},
    })
}

fn request(challenge: &[u8; 32]) -> Value {
    json!({"challenge": b64(challenge), "rpId": "app.example.com"})
}

/// The answer to a registration with these bytes in it.
fn creation_answer(id: &[u8], client_data: &[u8], object: &[u8]) -> NewCredential {
    new_credential(&json!({
        "id": b64(id),
        "type": "public-key",
        "response": {"clientDataJSON": b64(client_data), "attestationObject": b64(object)},
    }))
}

/// The answer to a login with these bytes in it.
fn login_answer(
    id: &[u8],
    client_data: &[u8],
    data: &[u8],
    signature: &[u8],
    user_handle: Option<&[u8]>,
) -> SignedCredential {
    signed_credential(&json!({
        "id": b64(id),
        "type": "public-key",
        "response": {
            "clientDataJSON": b64(client_data),
            "authenticatorData": b64(data),
            "signature": b64(signature),
            "userHandle": user_handle.map(b64),
        },
    }))
}

fn new_credential(answer: &Value) -> NewCredential {
    serde_json::from_value(answer.clone()).unwrap()
}

fn signed_credential(answer: &Value) -> SignedCredential {
    serde_json::from_value(answer.clone()).unwrap()
}

/// Runs a registration with a fresh challenge.
fn register(device: &mut Authenticator) -> Result<Registered, Refusal> {
    let (challenge, handle) = (random(), random());
    let answer = device.create(&creation(&challenge, &handle));
    verifier().register(&challenge, &handle, &new_credential(&answer))
}

/// A registered device and what is stored of it.
fn enrolled(mut device: Authenticator) -> (Authenticator, Known) {
    let made = register(&mut device).unwrap();
    let known = Known {
        credential_id: made.credential_id,
        public_key: made.public_key,
        counter: made.counter,
        backup_eligible: made.backup_eligible,
        user_handle: device.user_handle.clone(),
    };
    (device, known)
}

/// Runs a login with a fresh challenge.
fn sign(device: &mut Authenticator, known: &Known, handle: Handle) -> Result<Signed, Refusal> {
    let challenge = random();
    let answer = device.get(&request(&challenge));
    verifier().verify(&challenge, handle, &signed_credential(&answer), known)
}

#[test]
fn a_synced_passkey_registers_and_signs_with_a_counter_of_zero_for_good() {
    let mut device = Authenticator::synced(APP);
    let made = register(&mut device).unwrap();
    assert_eq!(
        made,
        Registered {
            credential_id: device.credential_id.clone(),
            public_key: device.key.cose(),
            counter: 0,
            backup_eligible: true,
            backed_up: true,
        }
    );
    let (mut device, known) = enrolled(device);
    for _login in 0..3 {
        assert_eq!(
            sign(&mut device, &known, Handle::Required),
            Ok(Signed {
                counter: 0,
                backed_up: true
            })
        );
    }
    // It may leave the cloud again.
    device.flags = UP | UV | BE;
    assert_eq!(
        sign(&mut device, &known, Handle::Required),
        Ok(Signed {
            counter: 0,
            backed_up: false
        })
    );
}

#[test]
fn a_security_key_registers_and_signs_with_a_growing_counter() {
    let made = register(&mut Authenticator::security_key(APP)).unwrap();
    assert_eq!(made.counter, 1);
    assert!(!made.backup_eligible && !made.backed_up);
    let (mut device, mut known) = enrolled(Authenticator::security_key(APP));
    for expected in 2..5 {
        let signed = sign(&mut device, &known, Handle::Required).unwrap();
        assert_eq!(signed.counter, expected);
        assert!(!signed.backed_up);
        known.counter = signed.counter;
    }
}

#[test]
fn a_counter_that_does_not_grow_is_refused() {
    let (mut device, mut known) = enrolled(Authenticator::security_key(APP));
    device.step = 0;
    for (stored, sent, good) in [
        (5, 6, true),
        (5, 5, false),
        (5, 4, false),
        (5, 0, false),
        (0, 1, true),
        (0, 0, true),
        (u32::MAX, u32::MAX, false),
        (u32::MAX - 1, u32::MAX, true),
    ] {
        known.counter = stored;
        device.counter = sent;
        let result = sign(&mut device, &known, Handle::Required);
        if good {
            assert_eq!(result.unwrap().counter, sent, "{stored} {sent}");
        } else {
            assert_eq!(result, Err(Refusal::Counter), "{stored} {sent}");
        }
    }
}

#[test]
fn another_origin_is_refused() {
    for origin in [
        "https://evil.example",
        "https://example.com",
        "https://site.example.com",
        "https://app.example.com.evil.example",
        "https://app.example.com:8443",
        "http://app.example.com",
        "https://app.example.com/",
        "",
    ] {
        let mut device = Authenticator::synced(origin);
        assert_eq!(register(&mut device), Err(Refusal::Origin), "{origin}");
        let (mut device, known) = enrolled(Authenticator::synced(APP));
        origin.clone_into(&mut device.origin);
        assert_eq!(
            sign(&mut device, &known, Handle::Required),
            Err(Refusal::Origin),
            "{origin}"
        );
    }
}

#[test]
fn the_port_belongs_to_the_origin_and_not_to_the_relying_party() {
    let verifier = verifier_of("http://localhost:8080");
    let (challenge, handle) = (random(), random());
    let mut options = creation(&challenge, &handle);
    options["rp"]["id"] = Value::from("localhost");
    let answer = Authenticator::synced("http://localhost:8080").create(&options);
    assert!(
        verifier
            .register(&challenge, &handle, &new_credential(&answer))
            .is_ok()
    );
    let answer = Authenticator::synced("http://localhost").create(&options);
    assert_eq!(
        verifier.register(&challenge, &handle, &new_credential(&answer)),
        Err(Refusal::Origin)
    );
}

#[test]
fn a_ceremony_in_a_foreign_frame_is_refused() {
    let mut device = Authenticator::synced(APP);
    device.cross_origin = true;
    assert_eq!(register(&mut device), Err(Refusal::Malformed));
    let (mut device, known) = enrolled(Authenticator::synced(APP));
    device.cross_origin = true;
    assert_eq!(
        sign(&mut device, &known, Handle::Required),
        Err(Refusal::Malformed)
    );
}

#[test]
fn another_relying_party_is_refused() {
    for rp_id in ["example.com", "evil.example", "APP.example.com", ""] {
        let mut device = Authenticator::synced(APP);
        device.rp_id = Some(rp_id.to_owned());
        assert_eq!(register(&mut device), Err(Refusal::RelyingParty), "{rp_id}");
        let (mut device, known) = enrolled(Authenticator::synced(APP));
        device.rp_id = Some(rp_id.to_owned());
        assert_eq!(
            sign(&mut device, &known, Handle::Required),
            Err(Refusal::RelyingParty),
            "{rp_id}"
        );
    }
}

#[test]
fn presence_and_verification_of_the_person_are_required() {
    for (flags, refused) in [
        (UP, Refusal::NotVerified),
        (UV, Refusal::NotPresent),
        (0, Refusal::NotPresent),
        (UP | UV | BS, Refusal::Malformed),
    ] {
        let mut device = Authenticator::security_key(APP);
        device.flags = flags;
        assert_eq!(register(&mut device), Err(refused), "{flags}");
        let (mut device, known) = enrolled(Authenticator::security_key(APP));
        device.flags = flags;
        assert_eq!(
            sign(&mut device, &known, Handle::Required),
            Err(refused),
            "{flags}"
        );
    }
}

#[test]
fn a_signature_of_another_key_is_refused() {
    let (device, known) = enrolled(Authenticator::synced(APP));
    for key in [Key::es256(), Key::ed25519()] {
        let mut thief = Authenticator {
            key,
            ..device.clone()
        };
        assert_eq!(
            sign(&mut thief, &known, Handle::Required),
            Err(Refusal::Signature)
        );
    }
}

#[test]
fn a_foreign_credential_is_refused() {
    let (mut device, known) = enrolled(Authenticator::synced(APP));
    let (_other, other) = enrolled(Authenticator::synced(APP));
    // The right signature, looked up under the wrong passkey.
    assert_eq!(
        sign(&mut device, &other, Handle::Optional),
        Err(Refusal::Signature)
    );
    // The id alone does not help: the key and the user handle are the other one's.
    let mixed = Known {
        credential_id: known.credential_id.clone(),
        ..other
    };
    assert_eq!(
        sign(&mut device, &mixed, Handle::Optional),
        Err(Refusal::UserHandle)
    );
    let mixed = Known {
        user_handle: known.user_handle,
        ..mixed
    };
    assert_eq!(
        sign(&mut device, &mixed, Handle::Optional),
        Err(Refusal::Signature)
    );
}

#[test]
fn the_user_handle_has_to_be_the_right_one() {
    let (mut device, known) = enrolled(Authenticator::security_key(APP));
    device.names_user = false;
    assert_eq!(
        sign(&mut device, &known, Handle::Required),
        Err(Refusal::UserHandle)
    );
    assert!(sign(&mut device, &known, Handle::Optional).is_ok());
    device.names_user = true;
    device.user_handle = random::<64>().to_vec();
    for handle in [Handle::Required, Handle::Optional] {
        assert_eq!(sign(&mut device, &known, handle), Err(Refusal::UserHandle));
    }
}

#[test]
fn a_passkey_cannot_change_between_bound_and_synced() {
    let (mut device, known) = enrolled(Authenticator::security_key(APP));
    device.flags = UP | UV | BE;
    assert_eq!(
        sign(&mut device, &known, Handle::Required),
        Err(Refusal::Backup)
    );
}

#[test]
fn an_answer_to_another_challenge_or_ceremony_is_refused() {
    let (mut device, known) = enrolled(Authenticator::synced(APP));
    let (first, second) = (random(), random());
    let answer = signed_credential(&device.get(&request(&first)));
    assert_eq!(
        verifier().verify(&second, Handle::Required, &answer, &known),
        Err(Refusal::Challenge)
    );
    let handle = random();
    let made = new_credential(&device.create(&creation(&first, &handle)));
    assert_eq!(
        verifier().register(&second, &handle, &made),
        Err(Refusal::Challenge)
    );
    // The client data of a login in a registration, and the other way round.
    let mut mixed = made.clone();
    mixed
        .response
        .client_data_json
        .clone_from(&answer.response.client_data_json);
    assert_eq!(
        verifier().register(&first, &handle, &mixed),
        Err(Refusal::Kind)
    );
    let mut mixed = answer;
    mixed.response.client_data_json = made.response.client_data_json;
    assert_eq!(
        verifier().verify(&first, Handle::Required, &mixed, &known),
        Err(Refusal::Kind)
    );
}

#[test]
fn only_the_offered_algorithms_are_registered() {
    assert_eq!(ALGORITHMS, [-7, -257]);
    let (challenge, handle) = (random(), random());
    let mut device = Authenticator::synced(APP);
    let answer = device.create(&creation(&challenge, &handle));
    // {3: -7} of the COSE key becomes {3: -35} (ES384) and the curve P-384 with it.
    let mut object = unb64(answer["response"]["attestationObject"].as_str().unwrap());
    let key = device.key.cose();
    let at = object
        .windows(key.len())
        .position(|window| window == key)
        .unwrap();
    let foreign = [&[0xa5, 0x01, 0x02, 0x03, 0x38, 0x22][..], &key[5..]].concat();
    object.truncate(at);
    object.extend_from_slice(&foreign);
    // One byte more of authenticator data.
    let length = object
        .windows(8)
        .position(|window| window == b"authData")
        .unwrap()
        + 10;
    object[length] += 1;
    let mut made = new_credential(&answer);
    made.response.attestation_object = b64(&object);
    assert_eq!(
        verifier().register(&challenge, &handle, &made),
        Err(Refusal::Algorithm)
    );
}

#[test]
fn the_id_beside_the_attested_one_has_to_be_the_same() {
    let (challenge, handle) = (random(), random());
    let answer = Authenticator::synced(APP).create(&creation(&challenge, &handle));
    for id in [b64(&[1, 2, 3]), "A".to_owned()] {
        let mut made = new_credential(&answer);
        made.id = id;
        assert_eq!(
            verifier().register(&challenge, &handle, &made),
            Err(Refusal::Malformed)
        );
    }
}

#[test]
fn every_refusal_has_a_name_of_its_own() {
    let all = [
        (Refusal::Malformed, "malformed"),
        (Refusal::Kind, "kind"),
        (Refusal::Challenge, "challenge"),
        (Refusal::Origin, "origin"),
        (Refusal::RelyingParty, "relying_party"),
        (Refusal::NotPresent, "not_present"),
        (Refusal::NotVerified, "not_verified"),
        (Refusal::Algorithm, "algorithm"),
        (Refusal::UserHandle, "user_handle"),
        (Refusal::Signature, "signature"),
        (Refusal::Counter, "counter"),
        (Refusal::Backup, "backup"),
    ];
    for (refusal, code) in all {
        assert_eq!(refusal.code(), code);
        assert_eq!(
            refusal.to_string(),
            format!("the passkey was refused: {code}")
        );
    }
}

#[test]
fn base64url_is_canonical() {
    assert_eq!(encode(&[0xfb, 0xff]), "-_8");
    assert_eq!(decode("-_8"), Some(vec![0xfb, 0xff]));
    for bad in ["-_9", "-_8=", "+/8", "A", "-_ 8"] {
        assert_eq!(decode(bad), None, "{bad}");
    }
}

/// Flips one bit of a base64url member.
fn flip(text: &str, at: usize, bit: u8) -> String {
    let mut bytes = unb64(text);
    let index = at % bytes.len();
    bytes[index] ^= 1 << bit;
    b64(&bytes)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// One changed bit anywhere in what was signed, or in the signature, is refused.
    #[test]
    fn no_changed_bit_passes(
        security_key in any::<bool>(), member in 0_usize..4, at in any::<usize>(), bit in 0_u8..8,
    ) {
        let device = if security_key {
            Authenticator::security_key(APP)
        } else {
            Authenticator::synced(APP)
        };
        let (mut device, known) = enrolled(device);
        let challenge = random();
        let mut answer = signed_credential(&device.get(&request(&challenge)));
        let response = &mut answer.response;
        match member {
            0 => response.client_data_json = flip(&response.client_data_json, at, bit),
            1 => response.authenticator_data = flip(&response.authenticator_data, at, bit),
            2 => response.signature = flip(&response.signature, at, bit),
            _ => {
                response.user_handle =
                    response.user_handle.as_deref().map(|text| flip(text, at, bit));
            }
        }
        prop_assert!(
            verifier().verify(&challenge, Handle::Required, &answer, &known).is_err()
        );
    }

    #[test]
    fn base64url_round_trips(bytes in prop::collection::vec(any::<u8>(), 0..80)) {
        prop_assert_eq!(decode(&encode(&bytes)), Some(bytes));
    }

    /// Text that no authenticator made never panics and never passes.
    #[test]
    fn arbitrary_text_is_refused(
        id in "[A-Za-z0-9_-]{0,40}", data in "[A-Za-z0-9_-]{0,200}", other in "[A-Za-z0-9_-]{0,200}",
    ) {
        let made = new_credential(&json!({
            "id": id, "type": "public-key",
            "response": {"clientDataJSON": data, "attestationObject": other},
        }));
        prop_assert!(verifier().register(&[7; 32], &[7; 64], &made).is_err());
        let signed = signed_credential(&json!({
            "id": id, "type": "public-key",
            "response": {
                "clientDataJSON": data, "authenticatorData": other, "signature": other,
                "userHandle": id,
            },
        }));
        let known = Known {
            credential_id: decode(&id).unwrap_or_default(),
            public_key: Vec::new(),
            counter: 0,
            backup_eligible: false,
            user_handle: decode(&id).unwrap_or_default(),
        };
        prop_assert!(verifier().verify(&[7; 32], Handle::Required, &signed, &known).is_err());
    }
}
