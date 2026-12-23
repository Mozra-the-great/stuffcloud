//! Feeds arbitrary text to the parser of the secrets key file (`stuffcloud_core::keyring`). Fails
//! on a panic; on an accepted file with no key, too many keys, an id that is none or is there
//! twice; on an accepted file that is not made of exactly those lines; on a key that does not
//! encrypt and decrypt; and on an error that is not one of the fixed sentences, which would repeat
//! key material in the log. The same text is read as a sealed secret in one text
//! ([`stuffcloud_core::keyring::Sealed::from_text`]): what is accepted is written back as it was.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::keyring::{
    KEY_BASE64_LEN, KeyFileError, Keyring, LineProblem, MAX_KEYS, NONCE_BYTES, Place, Sealed,
    is_key_id,
};
use stuffcloud_core::secret::Secret;

const PLACE: Place<'static> = Place {
    kind: "settings",
    key: "smtp",
    field: "password",
    bound: r#"[["host","smtp.example.com"]]"#,
};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(sealed) = Sealed::from_text(text) {
        assert_eq!(sealed.to_text(), text);
        assert!(is_key_id(&sealed.key_id));
    }
    match Keyring::parse(text) {
        Ok(ring) => {
            let ids: Vec<&str> = ring.ids().collect();
            assert!((1..=MAX_KEYS).contains(&ids.len()));
            assert_eq!(ids.first(), Some(&ring.active_id()));
            for (index, id) in ids.iter().enumerate() {
                assert!(is_key_id(id));
                assert!(!ids[..index].contains(id));
            }
            // Exactly the lines of the file: nothing is skipped but empty lines.
            let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
            assert_eq!(lines.len(), ids.len());
            for (line, id) in lines.iter().zip(&ids) {
                let (name, key) = line.split_once(':').unwrap();
                assert_eq!((name, key.len()), (*id, KEY_BASE64_LEN));
            }
            let secret = Secret::new("artificial".to_owned());
            let sealed = ring
                .seal_with_nonce([1; NONCE_BYTES], &PLACE, &secret)
                .unwrap();
            assert_eq!(ring.open(&PLACE, &sealed), Ok(secret));
            assert_eq!(Sealed::from_text(&sealed.to_text()), Some(sealed));
        }
        Err(error) => {
            let lines = text.lines().count();
            let known = [
                LineProblem::NoSeparator,
                LineProblem::Id,
                LineProblem::Key,
                LineProblem::Placeholder,
                LineProblem::DuplicateId,
                LineProblem::DuplicateKey,
            ];
            match error {
                KeyFileError::Empty => assert!(text.lines().all(str::is_empty)),
                KeyFileError::TooMany => assert!(lines > MAX_KEYS),
                KeyFileError::Line { number, problem } => {
                    assert!((1..=lines).contains(&number));
                    assert!(known.contains(&problem));
                    assert_eq!(error.to_string(), format!("line {number}: {problem}"));
                }
                other => panic!("an unknown error: {other:?}"),
            }
        }
    }
});
