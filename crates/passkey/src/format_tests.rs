use proptest::prelude::*;

use super::*;

/// A CBOR value to write.
#[derive(Debug, Clone)]
enum Value {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    Map(Vec<(i64, Value)>),
    Tag(Box<Value>),
    Bool(bool),
}

/// The head of an item, as short as possible.
fn head(major: u8, argument: u64) -> Vec<u8> {
    let bytes = argument.to_be_bytes();
    let (info, argument) = match argument {
        0..=23 => return vec![(major << 5) | bytes[7]],
        24..=0xff => (0x18, &bytes[7..]),
        0x100..=0xffff => (0x19, &bytes[6..]),
        0x1_0000..=0xffff_ffff => (0x1a, &bytes[4..]),
        _ => (0x1b, &bytes[..]),
    };
    [&[(major << 5) | info], argument].concat()
}

fn length(of: usize) -> u64 {
    u64::try_from(of).unwrap()
}

fn write(value: &Value) -> Vec<u8> {
    match value {
        Value::Int(number) => match u64::try_from(*number) {
            Ok(number) => head(0, number),
            Err(_) => head(1, u64::try_from(!*number).unwrap()),
        },
        Value::Bytes(bytes) => [&head(2, length(bytes.len())), &bytes[..]].concat(),
        Value::Text(text) => [&head(3, length(text.len())), text.as_bytes()].concat(),
        Value::Array(items) => {
            let mut out = head(4, length(items.len()));
            for item in items {
                out.extend(write(item));
            }
            out
        }
        Value::Map(members) => {
            let mut out = head(5, length(members.len()));
            for (key, member) in members {
                out.extend(write(&Value::Int(*key)));
                out.extend(write(member));
            }
            out
        }
        Value::Tag(inner) => [head(6, 1), write(inner)].concat(),
        Value::Bool(value) => vec![0xf4 | u8::from(*value)],
    }
}

/// What the reader has to make of it.
fn expected(value: &Value) -> Item<'_> {
    match value {
        Value::Int(number) => Item::Int(i128::from(*number)),
        Value::Bytes(bytes) => Item::Bytes(bytes),
        Value::Text(text) => Item::Text(text.as_bytes()),
        Value::Map(members) => Item::Map(
            members
                .iter()
                .map(|(key, member)| (Item::Int(i128::from(*key)), expected(member)))
                .collect(),
        ),
        Value::Array(_) | Value::Tag(_) | Value::Bool(_) => Item::Other,
    }
}

/// The one item that is all of `bytes`.
fn read(bytes: &[u8]) -> Option<Item<'_>> {
    let mut reader = Reader { rest: bytes };
    let item = reader.item(MAX_DEPTH)?;
    reader.rest.is_empty().then_some(item)
}

#[test]
fn numbers_of_every_width_are_read() {
    let max = i128::from(u64::MAX);
    for (bytes, number) in [
        (&[0x00][..], 0),
        (&[0x17], 23),
        (&[0x18, 0x18], 24),
        (&[0x18, 0xff], 255),
        (&[0x19, 0x01, 0x02], 0x0102),
        (&[0x1a, 0x01, 0x02, 0x03, 0x04], 0x0102_0304),
        (
            &[0x1b, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08],
            0x0102_0304_0506_0708,
        ),
        (&[0x1b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff], max),
        (&[0x20], -1),
        (&[0x26], -7),
        (&[0x39, 0x01, 0x00], -257),
        (
            &[0x3b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            -1 - max,
        ),
        // Longer than needed: authenticators write such lengths, and there is one way to read it.
        (&[0x19, 0x00, 0x05], 5),
    ] {
        assert_eq!(read(bytes), Some(Item::Int(number)), "{bytes:02x?}");
    }
}

#[test]
fn every_other_kind_is_read_to_its_end() {
    for bytes in [
        &[0x80][..],
        &[0x82, 0x01, 0x41, 0x02],
        &[0xc1, 0x01],
        &[0xf5],
        &[0xf8, 0xff],
        &[0xf9, 0x3c, 0x00],
        &[0xfa, 0, 0, 0, 0],
        &[0xfb, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        assert_eq!(read(bytes), Some(Item::Other), "{bytes:02x?}");
    }
    assert_eq!(read(&[0x42, 1, 2]), Some(Item::Bytes(&[1, 2])));
    assert_eq!(read(&[0x62, b'a', b'b']), Some(Item::Text(b"ab")));
    assert_eq!(read(&[0xa0]), Some(Item::Map(BTreeMap::new())));
}

#[test]
fn what_is_cut_off_or_has_no_length_is_refused() {
    for bytes in [
        &[][..],
        &[0x18],
        &[0x19, 0x01],
        &[0x1b, 0, 0, 0, 0, 0, 0, 0],
        &[0x42, 1],
        &[0x5b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0],
        &[0x9b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0],
        &[0x82, 0x01],
        &[0xa1, 0x01],
        &[0xc1],
        // Reserved, and indefinite lengths with their end.
        &[0x1c],
        &[0x1d],
        &[0x1e],
        &[0x5f, 0x41, 0x01, 0xff],
        &[0x7f, 0x61, b'a', 0xff],
        &[0x9f, 0xff],
        &[0xbf, 0xff],
        &[0xff],
    ] {
        assert_eq!(read(bytes), None, "{bytes:02x?}");
    }
}

#[test]
fn a_key_comes_once() {
    assert!(read(&[0xa2, 0x01, 0x02, 0x03, 0x02]).is_some());
    assert_eq!(read(&[0xa2, 0x01, 0x02, 0x01, 0x02]), None);
    // The same number, written longer.
    assert_eq!(read(&[0xa2, 0x01, 0x02, 0x18, 0x01, 0x02]), None);
    // 1 and h'01' are two keys.
    assert!(read(&[0xa2, 0x01, 0x02, 0x41, 0x01, 0x02]).is_some());
}

#[test]
fn nesting_has_an_end() {
    for (inner, opened) in [(0x81, 0x01), (0xc1, 0x01)] {
        let nested = |containers: usize| {
            let mut bytes = vec![inner; containers];
            bytes.push(opened);
            bytes
        };
        // The innermost item counts too.
        assert_eq!(read(&nested(MAX_DEPTH - 1)), Some(Item::Other));
        assert_eq!(read(&nested(MAX_DEPTH)), None);
        assert_eq!(read(&nested(100_000)), None);
    }
    // The member of a map, and its key.
    let maps = |count: usize| [vec![[0xa1, 0x01]; count].concat(), vec![0x01]].concat();
    assert!(read(&maps(MAX_DEPTH - 1)).is_some());
    assert_eq!(read(&maps(MAX_DEPTH)), None);
    let keys = |count: usize| [vec![0xa1; count], vec![0x01; count + 1]].concat();
    assert!(read(&keys(MAX_DEPTH - 1)).is_some());
    assert_eq!(read(&keys(MAX_DEPTH)), None);
}

#[test]
fn the_algorithm_is_member_3_of_a_whole_map() {
    assert_eq!(algorithm(&[0xa1, 0x03, 0x26]), Ok(-7));
    assert_eq!(
        algorithm(&[0xa2, 0x01, 0x02, 0x03, 0x39, 0x01, 0x00]),
        Ok(-257)
    );
    for bytes in [
        &[][..],
        &[0xa0],
        &[0xa1, 0x01, 0x26],
        &[0xa1, 0x03, 0x41, 0x26],
        &[0xa1, 0x03, 0x26, 0x00],
        &[0x82, 0x03, 0x26],
    ] {
        assert_eq!(algorithm(bytes), Err(Refusal::Malformed), "{bytes:02x?}");
    }
}

/// Authenticator data with these flags and this tail.
fn data(flags: u8, tail: &[u8]) -> Vec<u8> {
    [&[0; 32][..], &[flags, 0, 0, 0, 1], tail].concat()
}

#[test]
fn authenticator_data_is_read_to_its_end() {
    assert_eq!(authenticator_data(&data(0, &[])), Ok(()));
    assert_eq!(authenticator_data(&data(0x3f, &[])), Ok(()));
    assert_eq!(authenticator_data(&data(EXTENDED, &[0xa0])), Ok(()));
    let mut attested = vec![0; 16];
    attested.extend_from_slice(&[0, 1, 9, 0xa1, 0x03, 0x26]);
    assert_eq!(authenticator_data(&data(ATTESTED, &attested)), Ok(()));
    let mut both = attested.clone();
    both.push(0xa0);
    assert_eq!(
        authenticator_data(&data(ATTESTED | EXTENDED, &both)),
        Ok(())
    );
    for bad in [
        vec![],
        data(0, &[])[..36].to_vec(),
        data(0, &[0]),
        data(EXTENDED, &[]),
        data(EXTENDED, &[0x01]),
        data(ATTESTED, &[]),
        data(ATTESTED, &both),
        data(ATTESTED | EXTENDED, &attested),
        data(ATTESTED, attested.split_last().unwrap().1),
        data(ATTESTED, &attested[..17]),
    ] {
        assert_eq!(
            authenticator_data(&bad),
            Err(Refusal::Malformed),
            "{bad:02x?}"
        );
    }
    assert_eq!(
        read_authenticator_data(&data(ATTESTED | EXTENDED, &both))
            .unwrap()
            .attested,
        Some(Attested {
            id: &[9],
            key: &[0xa1, 0x03, 0x26]
        })
    );
    assert_eq!(
        read_authenticator_data(&data(0, &[])).unwrap().attested,
        None
    );
}

#[test]
fn the_members_of_an_attestation_object_have_their_types() {
    let object = |format: &[u8], statement: &[u8], auth: &[u8]| {
        [
            &[0xa3, 0x63][..],
            b"fmt",
            format,
            &[0x67],
            b"attStmt",
            statement,
            &[0x68],
            b"authData",
            auth,
        ]
        .concat()
    };
    let mut tail = vec![0; 16];
    tail.extend_from_slice(&[0, 1, 9, 0xa1, 0x03, 0x26]);
    let auth = write(&Value::Bytes(data(ATTESTED, &tail)));
    let none = write(&Value::Text("none".to_owned()));
    assert_eq!(
        attestation_object(&object(&none, &[0xa0], &auth)),
        Ok(Attested {
            id: &[9],
            key: &[0xa1, 0x03, 0x26]
        })
    );
    let without_key = write(&Value::Bytes(data(0, &[])));
    let as_bytes = write(&Value::Bytes(b"none".to_vec()));
    for bad in [
        object(&as_bytes, &[0xa0], &auth),
        object(&none, &[0x80], &auth),
        object(&none, &[0xa0], &[0x61, b'a']),
        object(&none, &[0xa0], &without_key),
        vec![0xa0],
        vec![0x80],
    ] {
        assert_eq!(
            attestation_object(&bad),
            Err(Refusal::Malformed),
            "{bad:02x?}"
        );
    }
}

#[test]
fn a_statement_with_a_certificate_names_es256() {
    let member = |name: &'static [u8], item| (Item::Text(name), item);
    let certificate = || member(b"x5c", Item::Other);
    let known = |format: &[u8], members: Vec<(Item<'static>, Item<'static>)>| {
        is_known_statement(format, &members.into_iter().collect())
    };
    let alg = |number| member(b"alg", Item::Int(number));
    assert!(known(b"none", vec![]));
    assert!(!known(b"none", vec![alg(-7)]));
    assert!(known(b"packed", vec![alg(-7), certificate()]));
    for other in [-8, -35, -257, 7] {
        assert!(!known(b"packed", vec![alg(other), certificate()]));
        // Without a certificate the library compares it with the passkey.
        assert!(known(b"packed", vec![alg(other)]));
    }
    assert!(!known(b"packed", vec![certificate()]));
    assert!(known(b"fido-u2f", vec![certificate()]));
    for format in [&b""[..], b"tpm", b"apple", b"android-key", b"NONE"] {
        assert!(!known(format, vec![]));
    }
}

#[test]
fn client_data_names_our_origin_and_no_frame() {
    const APP: &str = "https://app.example.com";
    let check = |text: &str| client_data(text.as_bytes(), APP);
    assert_eq!(check(r#"{"origin":"https://app.example.com"}"#), Ok(()));
    assert_eq!(
        check(r#"{"origin":"https:\u002f/app.example.com","crossOrigin":false,"topOrigin":null}"#),
        Ok(())
    );
    // The origin is the first thing that is wrong.
    assert_eq!(
        check(r#"{"origin":"https://example.com","crossOrigin":true}"#),
        Err(Refusal::Origin)
    );
    for bad in [
        "",
        "{}",
        "[]",
        r#"{"origin":1}"#,
        r#"{"origin":"https://app.example.com"} x"#,
        r#"{"origin":"https://app.example.com","crossOrigin":true}"#,
        r#"{"origin":"https://app.example.com","topOrigin":""}"#,
    ] {
        assert_eq!(check(bad), Err(Refusal::Malformed), "{bad}");
    }
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        any::<i64>().prop_map(Value::Int),
        prop::collection::vec(any::<u8>(), 0..40).prop_map(Value::Bytes),
        ".{0,12}".prop_map(Value::Text),
        any::<bool>().prop_map(Value::Bool),
    ];
    leaf.prop_recursive(4, 32, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
            prop::collection::btree_map(any::<i64>(), inner.clone(), 0..5)
                .prop_map(|members| Value::Map(members.into_iter().collect())),
            inner.prop_map(|tagged| Value::Tag(Box::new(tagged))),
        ]
    })
}

proptest! {
    /// What is written is read, and it ends where it ends: neither a byte less nor a byte more.
    #[test]
    fn what_is_written_is_read(value in value(), more in any::<u8>()) {
        let mut bytes = write(&value);
        prop_assert_eq!(read(&bytes), Some(expected(&value)));
        prop_assert_eq!(read(bytes.split_last().unwrap().1), None);
        bytes.push(more);
        prop_assert_eq!(read(&bytes), None);
    }

    /// No bytes make a reader panic, and what one accepts is all of its input.
    #[test]
    fn arbitrary_bytes_are_read_or_refused(
        bytes in prop::collection::vec(any::<u8>(), 0..200), more in any::<u8>(),
    ) {
        let _object = attestation_object(&bytes);
        let _client = client_data(&bytes, "https://app.example.com");
        let accepted = authenticator_data(&bytes).is_ok();
        let algorithm = algorithm(&bytes);
        let longer = [&bytes[..], &[more]].concat();
        if accepted {
            prop_assert!(authenticator_data(&longer).is_err());
        }
        if algorithm.is_ok() {
            prop_assert!(super::algorithm(&longer).is_err());
        }
    }
}
