//! What the library accepts and we do not (ADR 0031, addendum): each ceremony here is right in
//! every other respect and correctly signed. Beside each refusal is the same ceremony without the
//! one thing, which passes.

use proptest::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use stuffcloud_core::passkey::NewCredential;
use stuffcloud_passkey::{Handle, Known, Refusal, Registered, Signed};

use super::authenticator::{Key, UP, UV, b64, random};
use super::vectors::unhex;
use super::{APP, creation_answer, login_answer, verifier};

const CHALLENGE: [u8; 32] = [0x42; 32];
const HANDLE: [u8; 64] = [7; 64];
/// Attested credential data follows.
const AT: u8 = 0x40;
/// Extension data follows.
const ED: u8 = 0x80;
/// The model number of every registration here.
const MODEL: [u8; 16] = [0xaa; 16];

// --- CBOR ---

/// A CBOR head with a two-byte argument when one byte is not enough.
fn head(major: u8, argument: usize) -> Vec<u8> {
    let major = major << 5;
    match argument {
        0..=23 => vec![major | u8::try_from(argument).unwrap()],
        24..=255 => vec![major | 0x18, u8::try_from(argument).unwrap()],
        _ => {
            let [high, low] = u16::try_from(argument).unwrap().to_be_bytes();
            vec![major | 0x19, high, low]
        }
    }
}

fn bytes(content: &[u8]) -> Vec<u8> {
    [&head(2, content.len()), content].concat()
}

fn text(content: &str) -> Vec<u8> {
    [&head(3, content.len()), content.as_bytes()].concat()
}

/// A map of members that are written already.
fn map(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = head(5, members.len());
    for (name, value) in members {
        out.extend_from_slice(&text(name));
        out.extend_from_slice(value);
    }
    out
}

// --- the parts of a ceremony ---

fn client_data(kind: &str, origin: &str, more: &str) -> Vec<u8> {
    let challenge = b64(&CHALLENGE);
    format!(r#"{{"type":"{kind}","challenge":"{challenge}","origin":"{origin}"{more}}}"#)
        .into_bytes()
}

fn header(flags: u8, counter: u32) -> Vec<u8> {
    let mut data = Sha256::digest(b"app.example.com").to_vec();
    data.push(flags);
    data.extend_from_slice(&counter.to_be_bytes());
    data
}

/// The authenticator data of a registration.
fn attested(flags: u8, id: &[u8], cose: &[u8]) -> Vec<u8> {
    let mut data = header(flags | AT, 1);
    data.extend_from_slice(&MODEL);
    data.extend_from_slice(&u16::try_from(id.len()).unwrap().to_be_bytes());
    data.extend_from_slice(id);
    data.extend_from_slice(cose);
    data
}

fn object(format: &str, statement: Vec<u8>, data: &[u8]) -> Vec<u8> {
    map(&[
        ("fmt", text(format)),
        ("attStmt", statement),
        ("authData", bytes(data)),
    ])
}

fn creation() -> Vec<u8> {
    client_data("webauthn.create", APP, "")
}

fn register(answer: &NewCredential) -> Result<Registered, Refusal> {
    verifier().register(&CHALLENGE, &HANDLE, answer)
}

/// Registers a key whose authenticator data and client data are given.
fn register_plain(id: &[u8], client: &[u8], data: &[u8]) -> Result<Registered, Refusal> {
    register(&creation_answer(
        id,
        client,
        &object("none", map(&[]), data),
    ))
}

/// Logs in with `key`, which signs the authenticator data and the client data as they are.
fn login(key: &Key, cose: &[u8], client: &[u8], data: &[u8]) -> Result<Signed, Refusal> {
    let signature = key.sign(&[data, &Sha256::digest(client)[..]].concat());
    let known = Known {
        credential_id: vec![9; 16],
        public_key: cose.to_vec(),
        counter: 0,
        backup_eligible: false,
        user_handle: HANDLE.to_vec(),
    };
    verifier().verify(
        &CHALLENGE,
        Handle::Required,
        &login_answer(&[9; 16], client, data, &signature, Some(&HANDLE)),
        &known,
    )
}

/// Both ceremonies with the same change of the client data.
fn both_with_client(origin: &str, more: &str) -> [Result<(), Refusal>; 2] {
    let key = Key::es256();
    let data = attested(UP | UV, &[9; 16], &key.cose());
    [
        register_plain(
            &[9; 16],
            &client_data("webauthn.create", origin, more),
            &data,
        )
        .map(|_made| ()),
        login(
            &key,
            &key.cose(),
            &client_data("webauthn.get", origin, more),
            &header(UP | UV, 1),
        )
        .map(|_signed| ()),
    ]
}

/// Both ceremonies with `more` after the last member of the authenticator data.
fn both_with_data(flags: u8, more: &[u8]) -> [Result<(), Refusal>; 2] {
    let key = Key::es256();
    let with = |mut data: Vec<u8>| {
        data.extend_from_slice(more);
        data
    };
    [
        register_plain(
            &[9; 16],
            &creation(),
            &with(attested(flags, &[9; 16], &key.cose())),
        )
        .map(|_made| ()),
        login(
            &key,
            &key.cose(),
            &client_data("webauthn.get", APP, ""),
            &with(header(flags, 1)),
        )
        .map(|_signed| ()),
    ]
}

// --- client data ---

#[test]
fn the_origin_is_compared_letter_by_letter() {
    assert_eq!(both_with_client(APP, ""), [Ok(()); 2]);
    // The same letters, written with a JSON escape.
    assert_eq!(
        both_with_client("https:\\/\\/app.example.com", ""),
        [Ok(()); 2]
    );
    for origin in [
        "https://app.example.com/",
        "https://app.example.com:443",
        "https://APP.example.com",
        "HTTPS://app.example.com",
        "https://app.example.com/a?b#c",
        "https://user@app.example.com",
        " https://app.example.com",
        "https:app.example.com",
    ] {
        assert_eq!(
            both_with_client(origin, ""),
            [Err(Refusal::Origin); 2],
            "{origin}"
        );
    }
}

#[test]
fn a_page_around_ours_is_refused_however_it_is_said() {
    for more in [
        r#","crossOrigin":false"#,
        r#","topOrigin":null"#,
        r#","unknown":{"a":[1]}"#,
    ] {
        assert_eq!(both_with_client(APP, more), [Ok(()); 2], "{more}");
    }
    for more in [
        r#","crossOrigin":true"#,
        r#","crossOrigin":null"#,
        r#","crossOrigin":"false""#,
        r#","topOrigin":"https://app.example.com""#,
        r#","topOrigin":"https://example.org""#,
        r#","topOrigin":false"#,
        // Two readers could take one each.
        r#","origin":"https://app.example.com""#,
        r#","crossOrigin":true,"crossOrigin":false"#,
    ] {
        assert_eq!(
            both_with_client(APP, more),
            [Err(Refusal::Malformed); 2],
            "{more}"
        );
    }
}

// --- authenticator data ---

#[test]
fn authenticator_data_ends_where_its_last_member_ends() {
    let extension = map(&[("example", vec![0x01])]);
    assert_eq!(both_with_data(UP | UV, &[]), [Ok(()); 2]);
    assert_eq!(both_with_data(UP | UV | ED, &extension), [Ok(()); 2]);
    for (flags, more) in [
        (UP | UV, vec![0]),
        (UP | UV, extension.clone()),
        (UP | UV | ED, vec![]),
        (UP | UV | ED, [&extension[..], &[0]].concat()),
        // Not a map; and a map with the same name twice.
        (UP | UV | ED, vec![0x80]),
        (
            UP | UV | ED,
            map(&[("example", vec![0x01]), ("example", vec![0x01])]),
        ),
    ] {
        assert_eq!(
            both_with_data(flags, &more),
            [Err(Refusal::Malformed); 2],
            "{flags:02x} {more:02x?}"
        );
    }
}

#[test]
fn a_credential_id_has_1_to_1023_bytes() {
    let cose = Key::es256().cose();
    for (length, good) in [(0, false), (1, true), (1023, true), (1024, false)] {
        let id = vec![9; length];
        let made = register_plain(&id, &creation(), &attested(UP | UV, &id, &cose));
        assert_eq!(
            made.map(|made| made.credential_id),
            if good {
                Ok(id)
            } else {
                Err(Refusal::Malformed)
            },
            "{length}"
        );
    }
}

#[test]
fn a_registration_without_a_key_is_refused() {
    assert_eq!(
        register_plain(&[9; 16], &creation(), &header(UP | UV, 1)),
        Err(Refusal::Malformed)
    );
}

// --- CBOR ---

#[test]
fn an_attestation_object_is_one_map_with_each_member_once() {
    let cose = Key::es256().cose();
    let data = attested(UP | UV, &[9; 16], &cose);
    let (fmt, statement) = (("fmt", text("none")), ("attStmt", map(&[])));
    let auth = ("authData", bytes(&data));
    let run = |object: &[u8]| register(&creation_answer(&[9; 16], &creation(), object)).err();
    let good = map(&[fmt.clone(), statement.clone(), auth.clone()]);
    assert_eq!(run(&good), None);
    // A member more is no member twice.
    assert_eq!(
        run(&map(&[
            fmt.clone(),
            statement.clone(),
            auth.clone(),
            ("more", text("x"))
        ])),
        None
    );

    let indefinite = [&[0xbf], &good[1..], &[0xff]].concat();
    // The authenticator data in chunks.
    let in_chunks = [&[0x5f], &bytes(&data)[..], &[0xff]].concat();
    let chunked = map(&[fmt.clone(), statement.clone(), ("authData", in_chunks)]);
    for (name, bent) in [
        ("bytes after the end", [&good[..], &[0]].concat()),
        (
            "a second statement",
            map(&[
                fmt.clone(),
                statement.clone(),
                auth.clone(),
                statement.clone(),
            ]),
        ),
        (
            "a second format",
            map(&[fmt.clone(), statement.clone(), auth.clone(), fmt.clone()]),
        ),
        ("indefinite map", indefinite),
        ("indefinite bytes", chunked),
        ("no format", map(&[statement.clone(), auth.clone()])),
        ("no statement", map(&[fmt.clone(), auth.clone()])),
        ("no data", map(&[fmt, statement])),
    ] {
        assert_eq!(run(&bent), Some(Refusal::Malformed), "{name}");
    }
}

// --- keys ---

/// {1: 2, 3: alg, -1: curve, -2: x, -3: y}
fn ec_key(algorithm: &[u8], curve: u8, x: &[u8], y: &[u8]) -> Vec<u8> {
    [
        &[0xa5, 0x01, 0x02, 0x03][..],
        algorithm,
        &[0x20, curve, 0x21],
        &bytes(x),
        &[0x22],
        &bytes(y),
    ]
    .concat()
}

/// {1: 3, 3: -257, -1: n, -2: e}
fn rsa_key(n: &[u8], e: &[u8]) -> Vec<u8> {
    [
        &[0xa4, 0x01, 0x03, 0x03, 0x39, 0x01, 0x00, 0x20][..],
        &bytes(n),
        &[0x21],
        &bytes(e),
    ]
    .concat()
}

/// An odd number of `length` bytes that starts with `first`.
fn modulus(first: &[u8], length: usize) -> Vec<u8> {
    let mut n = vec![0xa5; length];
    n[..first.len()].copy_from_slice(first);
    n
}

/// A key is refused at the registration, and at a login if it was stored: nothing is registered
/// that no login can use.
fn verdicts(cose: &[u8]) -> [Result<(), Refusal>; 2] {
    [
        register_plain(&[9; 16], &creation(), &attested(UP | UV, &[9; 16], cose)).map(|made| {
            assert_eq!(made.public_key, cose);
        }),
        login(
            &Key::es256(),
            cose,
            &client_data("webauthn.get", APP, ""),
            &header(UP | UV, 1),
        )
        .map(|_signed| ()),
    ]
}

#[test]
fn an_algorithm_belongs_to_one_kind_of_key() {
    let p256 = Key::es256().cose();
    let (x, y) = (&p256[10..42], &p256[45..77]);
    // A good key, and the signature of another one.
    let good = [Ok(()), Err(Refusal::Signature)];
    assert_eq!(verdicts(&p256), good);
    assert_eq!(verdicts(&ec_key(&[0x26], 1, x, y)), good);

    // A point of P-384, the base point, under ES256 (-7) and ES384 (-35).
    let gx = "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7";
    let gy = "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f";
    let (gx, gy) = (unhex(gx), unhex(gy));
    assert_eq!(
        verdicts(&ec_key(&[0x26], 2, &gx, &gy)),
        [Err(Refusal::Malformed); 2]
    );
    assert_eq!(
        verdicts(&ec_key(&[0x38, 0x22], 2, &gx, &gy)),
        [Err(Refusal::Algorithm); 2]
    );
    // A point beside the curve, and bytes after the key.
    assert_eq!(
        verdicts(&ec_key(&[0x26], 1, y, x)),
        [Err(Refusal::Malformed); 2]
    );
    assert_eq!(
        verdicts(&[&p256[..], &[0]].concat()),
        [Err(Refusal::Malformed); 2]
    );
    // An algorithm named twice.
    let twice = [&[0xa6], &p256[1..], &[0x03, 0x26]].concat();
    assert_eq!(verdicts(&twice), [Err(Refusal::Malformed); 2]);
}

#[test]
fn ed25519_is_refused_by_name() {
    let key = Key::ed25519();
    assert_eq!(verdicts(&key.cose()), [Err(Refusal::Algorithm); 2]);
    // Also with its own right signature.
    assert_eq!(
        login(
            &key,
            &key.cose(),
            &client_data("webauthn.get", APP, ""),
            &header(UP | UV, 1)
        ),
        Err(Refusal::Algorithm)
    );
}

#[test]
fn an_rsa_key_has_2048_bits() {
    const E: [u8; 3] = [0x01, 0x00, 0x01];
    let good = [Ok(()), Err(Refusal::Signature)];
    assert_eq!(verdicts(&rsa_key(&modulus(&[0x80], 256), &E)), good);
    assert_eq!(verdicts(&rsa_key(&modulus(&[0xff], 256), &E)), good);
    for (name, key) in [
        ("2047 bits", rsa_key(&modulus(&[0x7f], 256), &E)),
        ("1024 bits", rsa_key(&modulus(&[0; 128], 256), &E)),
        ("a byte less", rsa_key(&modulus(&[0x80], 255), &E)),
        ("a byte more", rsa_key(&modulus(&[0x80], 257), &E)),
        ("a zero before it", rsa_key(&modulus(&[0, 0x80], 257), &E)),
        ("3072 bits", rsa_key(&modulus(&[0x80], 384), &E)),
        ("exponent 1", rsa_key(&modulus(&[0x80], 256), &[0, 0, 1])),
        ("exponent 2", rsa_key(&modulus(&[0x80], 256), &[0, 0, 2])),
        ("short exponent", rsa_key(&modulus(&[0x80], 256), &[3])),
    ] {
        assert_eq!(verdicts(&key), [Err(Refusal::Malformed); 2], "{name}");
    }
}

// --- attestation ---

/// A DER value.
fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = content.len();
    let mut out = vec![tag];
    match u8::try_from(length) {
        Ok(short) if short < 0x80 => out.push(short),
        Ok(long) => out.extend_from_slice(&[0x81, long]),
        Err(_) => {
            out.push(0x82);
            out.extend_from_slice(&u16::try_from(length).unwrap().to_be_bytes());
        }
    }
    out.extend_from_slice(content);
    out
}

fn sequence(parts: &[Vec<u8>]) -> Vec<u8> {
    der(0x30, &parts.concat())
}

/// An attestation certificate; what a test bends is a member.
struct Certificate {
    key: Key,
    /// The public key is written with 33 bytes.
    compressed: bool,
    country: Vec<u8>,
    organization: Vec<u8>,
    unit: Vec<u8>,
    name: Vec<u8>,
    /// The value of the extension with the model number.
    model: Option<Vec<u8>>,
}

impl Certificate {
    fn new() -> Self {
        Self {
            key: Key::es256(),
            compressed: false,
            country: der(0x13, b"AA"),
            organization: der(0x0c, b"Example"),
            unit: der(0x0c, b"Authenticator Attestation"),
            name: der(0x0c, b"Example key"),
            model: Some([&[0x04, 0x10], &MODEL[..]].concat()),
        }
    }

    fn der(&self) -> Vec<u8> {
        let ecdsa_sha256 = sequence(&[der(6, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
        let attribute = |last: u8, value: &[u8]| {
            der(
                0x31,
                &sequence(&[der(6, &[0x55, 0x04, last]), value.to_vec()]),
            )
        };
        let subject = sequence(&[
            attribute(6, &self.country),
            attribute(10, &self.organization),
            attribute(11, &self.unit),
            attribute(3, &self.name),
        ]);
        let cose = self.key.cose();
        let (x, y) = (&cose[10..42], &cose[45..77]);
        let point = if self.compressed {
            [&[0x02 | (y[31] & 1)], x].concat()
        } else {
            [&[0x04], x, y].concat()
        };
        let public_key = sequence(&[
            sequence(&[
                der(6, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]),
                der(6, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]),
            ]),
            der(3, &[&[0], &point[..]].concat()),
        ]);
        // Basic Constraints: no authority.
        let mut extensions = vec![sequence(&[
            der(6, &[0x55, 0x1d, 0x13]),
            der(4, &sequence(&[])),
        ])];
        if let Some(model) = &self.model {
            let id = [
                0x2b, 0x06, 0x01, 0x04, 0x01, 0x82, 0xe5, 0x1c, 0x01, 0x01, 0x04,
            ];
            extensions.push(sequence(&[der(6, &id), der(4, model)]));
        }
        let content = sequence(&[
            der(0xa0, &der(2, &[2])),
            der(2, &[1]),
            ecdsa_sha256.clone(),
            sequence(&[]),
            sequence(&[der(0x17, b"240101000000Z"), der(0x17, b"440101000000Z")]),
            subject,
            public_key,
            der(0xa3, &sequence(&extensions)),
        ]);
        // Nobody checks who signed the certificate.
        sequence(&[content, ecdsa_sha256, der(3, &[0, 1])])
    }
}

/// Registers a new key with a statement of `format` signed by the key of the certificate.
fn register_with(format: &str, algorithm: &[u8], certificate: &Certificate) -> Result<(), Refusal> {
    let cose = Key::es256().cose();
    let data = attested(UP | UV, &[9; 16], &cose);
    let client = creation();
    let hash = Sha256::digest(&client);
    let signed = if format == "packed" {
        [&data[..], &hash[..]].concat()
    } else {
        let (x, y) = (&cose[10..42], &cose[45..77]);
        [&[0], &data[..32], &hash[..], &[9; 16], &[4], x, y].concat()
    };
    let mut statement = vec![
        ("sig", bytes(&certificate.key.sign(&signed))),
        ("x5c", [head(4, 1), bytes(&certificate.der())].concat()),
    ];
    if format == "packed" {
        statement.push(("alg", algorithm.to_vec()));
    }
    register(&creation_answer(
        &[9; 16],
        &client,
        &object(format, map(&statement), &data),
    ))
    .map(|made| assert_eq!(made.public_key, cose))
}

#[test]
fn a_certificate_has_a_readable_form() {
    for format in ["packed", "fido-u2f"] {
        let run = |certificate: &Certificate| register_with(format, &[0x26], certificate);
        assert_eq!(run(&Certificate::new()), Ok(()), "{format}");
        assert_eq!(
            run(&Certificate {
                model: None,
                ..Certificate::new()
            }),
            Ok(()),
            "{format}"
        );
        assert_eq!(
            run(&Certificate {
                compressed: true,
                ..Certificate::new()
            }),
            Err(Refusal::Malformed),
            "{format}"
        );
        for model in [
            vec![],
            MODEL.to_vec(),
            [&[0x04, 0x0f], &MODEL[1..]].concat(),
            [&[0x05, 0x10], &MODEL[..]].concat(),
            [&[0x04, 0x11], &MODEL[..]].concat(),
            [&[0x04, 0x10], &MODEL[..], &[0]].concat(),
            [&[0x04, 0x11], &MODEL[..], &[0xaa]].concat(),
        ] {
            let certificate = Certificate {
                model: Some(model.clone()),
                ..Certificate::new()
            };
            assert_eq!(
                run(&certificate),
                Err(Refusal::Malformed),
                "{format} {model:02x?}"
            );
        }
    }
    // Another model than the one in the authenticator data.
    let certificate = Certificate {
        model: Some([&[0x04, 0x10], &[0xbb; 16][..]].concat()),
        ..Certificate::new()
    };
    assert_eq!(
        register_with("packed", &[0x26], &certificate),
        Err(Refusal::Malformed)
    );
}

#[test]
fn the_subject_of_a_packed_certificate_is_text() {
    let bad = der(0x0c, &[0xff]);
    for certificate in [
        Certificate {
            country: bad.clone(),
            ..Certificate::new()
        },
        Certificate {
            organization: bad.clone(),
            ..Certificate::new()
        },
        Certificate {
            name: bad.clone(),
            ..Certificate::new()
        },
        // The right letters, as bytes.
        Certificate {
            unit: der(0x04, b"Authenticator Attestation"),
            ..Certificate::new()
        },
        Certificate {
            unit: der(0x0c, b"Something else"),
            ..Certificate::new()
        },
    ] {
        assert_eq!(
            register_with("packed", &[0x26], &certificate),
            Err(Refusal::Malformed)
        );
        // This format has no rule about the subject.
        assert_eq!(register_with("fido-u2f", &[0x26], &certificate), Ok(()));
    }
}

#[test]
fn the_algorithm_of_a_statement_is_the_one_of_its_certificate() {
    // ES256 signed it; ES384, EdDSA and RS256 are claimed.
    for algorithm in [&[0x38, 0x22][..], &[0x27], &[0x39, 0x01, 0x00]] {
        assert_eq!(
            register_with("packed", algorithm, &Certificate::new()),
            Err(Refusal::Malformed),
            "{algorithm:02x?}"
        );
    }
}

#[test]
fn a_statement_with_a_wrong_signature_is_refused() {
    let key = Key::es256();
    let data = attested(UP | UV, &[9; 16], &key.cose());
    let hash = Sha256::digest(creation());
    let run = |signer: &Key| {
        let statement = map(&[
            ("alg", vec![0x26]),
            ("sig", bytes(&signer.sign(&[&data[..], &hash[..]].concat()))),
        ]);
        register(&creation_answer(
            &[9; 16],
            &creation(),
            &object("packed", statement, &data),
        ))
        .map(|_made| ())
    };
    assert_eq!(run(&key), Ok(()));
    assert_eq!(run(&Key::es256()), Err(Refusal::Signature));
}

#[test]
fn only_three_formats_of_attestation_are_taken() {
    let data = attested(UP | UV, &[9; 16], &Key::es256().cose());
    let run = |format: &str, statement: Vec<u8>| {
        register(&creation_answer(
            &[9; 16],
            &creation(),
            &object(format, statement, &data),
        ))
        .map(|_made| ())
    };
    assert_eq!(run("none", map(&[])), Ok(()));
    assert_eq!(
        run("none", map(&[("alg", vec![0x26])])),
        Err(Refusal::Malformed)
    );
    for format in [
        "",
        "None",
        "tpm",
        "android-key",
        "android-safetynet",
        "apple",
        "compound",
    ] {
        assert_eq!(run(format, map(&[])), Err(Refusal::Malformed), "{format}");
    }
}

// --- the stricter side of the library ---

/// The library refuses a few things the one before let pass. That is kept.
#[test]
fn the_library_refuses_client_data_that_is_not_plain() {
    let key = Key::es256();
    let good = client_data("webauthn.get", APP, "");
    let data = header(UP | UV, 1);
    assert!(login(&key, &key.cose(), &good, &data).is_ok());
    // A byte order mark before the JSON document, and bytes that are not UTF-8 in it.
    let marked = [&[0xef, 0xbb, 0xbf], &good[..]].concat();
    let mut garbled = client_data("webauthn.get", APP, r#","more":"x""#);
    let at = garbled.len() - 3;
    garbled[at] = 0xff;
    for client in [marked, garbled] {
        assert_eq!(
            login(&key, &key.cose(), &client, &data),
            Err(Refusal::Malformed)
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Whatever an authenticator may add as extension, the ceremony passes; whatever is after it or
    /// missing of it, the ceremony fails.
    #[test]
    fn extensions_are_read_to_their_end(
        names in prop::collection::btree_set("[a-z]{1,12}", 0..5), more in 1_usize..4,
    ) {
        let members: Vec<(&str, Vec<u8>)> =
            names.iter().map(|name| (name.as_str(), vec![0xf5])).collect();
        let extensions = map(&members);
        prop_assert_eq!(both_with_data(UP | UV | ED, &extensions), [Ok(()); 2]);
        let longer = [&extensions[..], &vec![0; more]].concat();
        prop_assert_eq!(both_with_data(UP | UV | ED, &longer), [Err(Refusal::Malformed); 2]);
        let shorter = &extensions[..extensions.len() - 1];
        prop_assert_eq!(both_with_data(UP | UV | ED, shorter), [Err(Refusal::Malformed); 2]);
    }

    /// What is registered can log in: the key a registration returns is one a login reads.
    #[test]
    fn a_registered_key_logs_in(id in prop::collection::vec(any::<u8>(), 1..64)) {
        let key = Key::es256();
        let made =
            register_plain(&id, &creation(), &attested(UP | UV, &id, &key.cose())).unwrap();
        prop_assert_eq!(made.credential_id, id);
        let signed = login(
            &key, &made.public_key, &client_data("webauthn.get", APP, ""), &header(UP | UV, 2),
        );
        prop_assert_eq!(signed, Ok(Signed { counter: 2, backed_up: false }));
    }

    /// Every changed bit of an attestation object either changes nothing we store beyond itself or
    /// is refused, and it never panics.
    #[test]
    fn a_changed_object_gives_what_it_says(at in any::<usize>(), bit in 0_u8..8) {
        let id: [u8; 16] = random();
        let mut object = object("none", map(&[]), &attested(UP | UV, &id, &Key::es256().cose()));
        let at = at % object.len();
        object[at] ^= 1 << bit;
        if let Ok(made) = register(&creation_answer(&id, &creation(), &object)) {
            prop_assert_eq!(made.credential_id, id);
            prop_assert!(object.ends_with(&made.public_key));
        }
    }
}

/// The document of the browser and this test's own builder agree.
#[test]
fn the_builder_writes_what_a_browser_writes() {
    let client: Value = serde_json::from_slice(&creation()).unwrap();
    assert_eq!(
        client,
        json!({"type": "webauthn.create", "challenge": b64(&CHALLENGE), "origin": APP})
    );
}
