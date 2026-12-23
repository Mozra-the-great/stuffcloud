//! Ceremonies nobody here signed: the test vectors of the WebAuthn specification, and passkeys as
//! the library before this one stored them.

use serde_json::Value;
use stuffcloud_core::passkey::{NewCredential, SignedCredential};
use stuffcloud_passkey::{Handle, Known, Refusal, Registered, Signed, Verifier, can_check, decode};

use super::{b64, creation_answer, login_answer, verifier, verifier_of};

const OFFICIAL: &str = include_str!("webauthn-level-3.json");
const STORED_BEFORE: &str = include_str!("stored-before.json");

pub(super) fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// A vector of the specification.
struct Official {
    section: String,
    id: Vec<u8>,
    /// The COSE key: the end of the attestation object.
    cose: Vec<u8>,
    registration_challenge: Vec<u8>,
    registration: NewCredential,
    login_challenge: Vec<u8>,
    login: SignedCredential,
}

fn official() -> Vec<Official> {
    let file: Value = serde_json::from_str(OFFICIAL).unwrap();
    let hex = |value: &Value| unhex(value.as_str().unwrap());
    file["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|vector| {
            let (made, signed) = (&vector["registration"], &vector["login"]);
            let (id, object) = (hex(&vector["id"]), hex(&made["object"]));
            let at = object
                .windows(id.len())
                .position(|window| window == id)
                .unwrap();
            Official {
                section: vector["section"].as_str().unwrap().to_owned(),
                cose: object[at + id.len()..].to_vec(),
                registration_challenge: hex(&made["challenge"]),
                registration: creation_answer(&id, &hex(&made["client"]), &object),
                login_challenge: hex(&signed["challenge"]),
                login: login_answer(
                    &id,
                    &hex(&signed["client"]),
                    &hex(&signed["data"]),
                    &hex(&signed["signature"]),
                    None,
                ),
                id,
            }
        })
        .collect()
}

fn specification() -> Verifier {
    verifier_of("https://example.org")
}

/// What becomes of each vector: its registration and its login. Most were made without checking the
/// person (`user_verified` is false), which we never accept.
#[test]
fn the_vectors_of_the_specification_get_the_verdict_of_our_rules() {
    use Refusal::{Algorithm, Malformed, NotVerified};
    let expected = [
        ("16.2.", Err(NotVerified), Err(NotVerified)),
        ("16.3.", Ok(()), Err(NotVerified)),
        // A page in a frame.
        ("16.4.", Err(Malformed), Err(Malformed)),
        ("16.5.", Err(Malformed), Err(Malformed)),
        // An id of 1023 bytes.
        ("16.6.", Err(NotVerified), Ok(())),
        ("16.7.", Ok(()), Ok(())),
        ("16.8.", Err(NotVerified), Err(Algorithm)),
        // 16.9 has a challenge of 128 bytes, see below.
        // RSA with more than 2048 bits.
        ("16.10.", Err(Malformed), Err(Malformed)),
        ("16.11.", Err(NotVerified), Err(Algorithm)),
        ("16.12.", Err(NotVerified), Err(Algorithm)),
        // Formats we do not take: TPM, Android key, Apple.
        ("16.13.", Err(Malformed), Ok(())),
        ("16.14.", Err(Malformed), Err(NotVerified)),
        ("16.15.", Err(Malformed), Err(NotVerified)),
        ("16.16.", Err(NotVerified), Err(NotVerified)),
    ];
    let mut expected = expected.into_iter();
    for vector in official() {
        let Ok(challenge) = <[u8; 32]>::try_from(vector.registration_challenge.as_slice()) else {
            assert!(vector.section.starts_with("16.9."), "{}", vector.section);
            assert_eq!(vector.login_challenge.len(), 128);
            continue;
        };
        let (section, registration, login) = expected.next().unwrap();
        assert!(vector.section.starts_with(section), "{}", vector.section);
        let made = specification().register(&challenge, &[7; 64], &vector.registration);
        assert_eq!(made.clone().map(|_made| ()), registration, "{section}");
        if let Ok(made) = made {
            assert_eq!(made.credential_id, vector.id, "{section}");
            assert_eq!(made.public_key, vector.cose, "{section}");
        }
        let flags = decode(&vector.login.response.authenticator_data).unwrap()[32];
        let known = Known {
            credential_id: vector.id,
            public_key: vector.cose,
            counter: 0,
            backup_eligible: flags & 0x08 != 0,
            user_handle: vec![7; 64],
        };
        let challenge = vector.login_challenge.try_into().unwrap();
        assert_eq!(
            specification()
                .verify(&challenge, Handle::Optional, &vector.login, &known)
                .map(|_signed| ()),
            login,
            "{section}"
        );
        // The same answer for our own address.
        assert!(
            verifier()
                .verify(&challenge, Handle::Optional, &vector.login, &known)
                .is_err()
        );
    }
    assert_eq!(expected.next(), None);
}

/// The `none` vectors say nothing about who made them, so nothing signs their flags: with the mark
/// that the person was checked they are good registrations.
#[test]
fn unsigned_vectors_register_once_the_person_was_verified() {
    for (section, length) in [("16.2.", 32), ("16.6.", 1023)] {
        let vector = official()
            .into_iter()
            .find(|vector| vector.section.starts_with(section))
            .unwrap();
        let mut object = decode(&vector.registration.response.attestation_object).unwrap();
        let at = object
            .windows(vector.id.len())
            .position(|window| window == vector.id)
            .unwrap();
        // The flags are before the counter, the model number and the length of the id.
        object[at - 23] |= 0x04;
        let mut answer = vector.registration;
        answer.response.attestation_object = b64(&object);
        let challenge = vector.registration_challenge.try_into().unwrap();
        let made = specification()
            .register(&challenge, &[7; 64], &answer)
            .unwrap();
        assert_eq!(made.credential_id, vector.id);
        assert_eq!(made.credential_id.len(), length);
        assert_eq!(made.public_key, vector.cose);
    }
}

fn member(value: &Value) -> Vec<u8> {
    decode(value.as_str().unwrap()).unwrap()
}

/// A stored passkey needs no conversion: the row the library before wrote is read as it is, and the
/// registration of then gives the same row today. Ed25519 and long RSA keys are the exception: this
/// library cannot check them, so they are refused by name and never by accident.
#[test]
fn passkeys_stored_by_the_library_before_keep_working() {
    let file: Value = serde_json::from_str(STORED_BEFORE).unwrap();
    let mut seen = Vec::new();
    for passkey in file["passkeys"].as_array().unwrap() {
        let name = passkey["name"].as_str().unwrap();
        seen.push(name);
        let (stored, made, signed) = (
            &passkey["stored"],
            &passkey["registration"],
            &passkey["login"],
        );
        let id = member(&stored["id"]);
        let known = Known {
            credential_id: id.clone(),
            public_key: member(&stored["cose"]),
            counter: u32::try_from(stored["counter"].as_u64().unwrap()).unwrap(),
            backup_eligible: stored["backup_eligible"].as_bool().unwrap(),
            user_handle: member(&stored["user_handle"]),
        };
        let backed_up = stored["backed_up"].as_bool().unwrap();
        let refused = match name {
            "ES256" | "RS256, 2048 bits" => None,
            "RS256, 3072 bits" => Some(Refusal::Malformed),
            _ => Some(Refusal::Algorithm),
        };
        assert_eq!(can_check(&known.public_key), refused.is_none(), "{name}");

        let answer = login_answer(
            &id,
            &member(&signed["client"]),
            &member(&signed["data"]),
            &member(&signed["signature"]),
            Some(&known.user_handle),
        );
        let challenge = member(&signed["challenge"]).try_into().unwrap();
        let login = |answer: &SignedCredential| {
            verifier().verify(&challenge, Handle::Required, answer, &known)
        };
        assert_eq!(
            login(&answer),
            refused.map_or(
                Ok(Signed {
                    counter: 4,
                    backed_up
                }),
                Err
            ),
            "{name}"
        );
        // And only with the right signature.
        let mut signature = member(&signed["signature"]);
        *signature.last_mut().unwrap() ^= 1;
        let mut forged = answer.clone();
        forged.response.signature = b64(&signature);
        assert_eq!(
            login(&forged),
            Err(refused.unwrap_or(Refusal::Signature)),
            "{name}"
        );

        let answer = creation_answer(&id, &member(&made["client"]), &member(&made["object"]));
        let handle = known.user_handle.as_slice().try_into().unwrap();
        assert_eq!(
            verifier().register(
                &member(&made["challenge"]).try_into().unwrap(),
                &handle,
                &answer
            ),
            refused.map_or_else(
                || Ok(Registered {
                    credential_id: id,
                    public_key: known.public_key.clone(),
                    counter: known.counter,
                    backup_eligible: known.backup_eligible,
                    backed_up,
                }),
                Err
            ),
            "{name}"
        );
    }
    assert_eq!(
        seen,
        ["ES256", "RS256, 2048 bits", "RS256, 3072 bits", "Ed25519"]
    );
}
