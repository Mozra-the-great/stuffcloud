//! Tests of [`crate::passkeys`]; the routes are tested end to end in `tests/integration`.

use super::*;

fn passkeys(address: &str) -> Passkeys {
    Passkeys::new(&Origin::parse(address.as_bytes()).unwrap())
}

/// A key we can check signatures with.
pub(crate) fn es256() -> Vec<u8> {
    let key = p256::ecdsa::SigningKey::from_slice(&[1; 32]).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    // {1: 2, 3: -7, -1: 1, -2: x, -3: y}
    let mut cose = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
    cose.extend_from_slice(point.x().unwrap());
    cose.extend_from_slice(&[0x22, 0x58, 0x20]);
    cose.extend_from_slice(point.y().unwrap());
    cose
}

/// The key of a passkey from before ADR 0034: {1: 1, 3: -8, -1: 6, -2: x}.
fn ed25519() -> Vec<u8> {
    let mut cose = vec![0xa4, 0x01, 0x01, 0x03, 0x27, 0x20, 0x06, 0x21, 0x58, 0x20];
    let key = ed25519_dalek::SigningKey::from_bytes(&[1; 32]);
    cose.extend_from_slice(key.verifying_key().as_bytes());
    cose
}

fn stored(rp_id: &str) -> Passkey {
    Passkey {
        id: 1,
        user_id: 2,
        public_id: PasskeyId::from_bytes([0x0f; 16]),
        credential_id: vec![1, 2, 3],
        public_key: es256(),
        user_handle: vec![5; USER_HANDLE_BYTES],
        rp_id: rp_id.to_owned(),
        name: "Phone".to_owned(),
        sign_count: 0,
        backup_eligible: true,
        backed_up: false,
        transports: vec!["usb".to_owned()],
        created_at: 0,
        updated_at: 1000,
        last_used_at: None,
    }
}

#[test]
fn the_relying_party_is_the_app_address() {
    let here = passkeys("https://app.example.com:8443");
    assert_eq!(here.rp_id(), Some("app.example.com"));
    let site = here.site().unwrap();
    assert_eq!(site.party.id(), "app.example.com");
    assert_eq!(site.party.origin(), "https://app.example.com:8443");
    assert_eq!(here.ceremonies().sizes(), [0, 0]);
}

#[test]
fn an_address_without_passkeys_says_why() {
    for (address, reason) in [
        ("https://192.0.2.1", NoPasskeys::NotADomain),
        ("http://app.example.com", NoPasskeys::NotSecure),
    ] {
        let here = passkeys(address);
        assert_eq!(here.rp_id(), None);
        let problem = here.site().unwrap_err();
        assert_eq!(problem.kind(), ProblemKind::PasskeysUnavailable);
        assert_eq!(problem.body().detail, Some(reason.to_string()));
    }
}

#[test]
fn a_browser_is_told_the_passkeys_of_this_address_only() {
    let old_key = Passkey {
        credential_id: vec![9],
        public_key: ed25519(),
        ..stored("app.example.com")
    };
    let all = [
        stored("app.example.com"),
        stored("old.example.com"),
        old_key,
    ];
    let told = references(&all, "app.example.com");
    assert_eq!(
        serde_json::to_value(&told).unwrap(),
        serde_json::json!([{"type": "public-key", "id": "AQID", "transports": ["usb"]}])
    );
}

#[test]
fn a_document_says_whether_the_passkey_works_here() {
    let passkey = stored("app.example.com");
    for (rp_id, usable) in [
        (Some("app.example.com"), true),
        (Some("example.com"), false),
        (None, false),
    ] {
        let document = document(&passkey, rp_id).unwrap();
        assert_eq!(document.meta.usable, usable);
        assert_eq!(document.meta.id, "0f".repeat(16));
        assert_eq!(document.meta.etag, format!("\"{}\"", passkey.etag()));
        assert_eq!(document.meta.updated_at, "1970-01-01T00:00:01Z");
        assert_eq!(document.meta.last_used_at, None);
        assert!(!document.meta.synced);
    }
}

#[test]
fn a_passkey_whose_key_we_cannot_check_is_not_usable() {
    let mut passkey = stored("app.example.com");
    assert!(is_usable(&passkey, Some("app.example.com")));
    for key in [ed25519(), Vec::new(), vec![1]] {
        passkey.public_key = key;
        assert!(!is_usable(&passkey, Some("app.example.com")));
        assert!(
            !document(&passkey, Some("app.example.com"))
                .unwrap()
                .meta
                .usable
        );
    }
}

#[test]
fn the_debug_output_shows_no_challenge_handle_or_token() {
    let here = passkeys("https://app.example.com");
    let party = &here.site().unwrap().party;
    let creation = creation_options(party, "alice", &[7; USER_HANDLE_BYTES], &[8; 32], &[]);
    assert_eq!(
        format!("{creation:?}"),
        "CreationOptions { rp: RelyingPartyEntity { id: \"app.example.com\", name: \"app.example.com\" }, user: PasskeyUser { name: \"alice\", .. }, .. }"
    );
    assert_eq!(
        format!("{:?}", request_options(party, &[8; 32], &[])),
        "RequestOptions { rp_id: \"app.example.com\", .. }"
    );
    let written = PasskeyWritten {
        result: WriteChange::Deleted,
        dry_run: false,
        diff: Vec::new(),
        resource: None,
        csrf_token: Some("5".repeat(64)),
    };
    assert_eq!(
        format!("{written:?}"),
        "PasskeyWritten { result: Deleted, dry_run: false, diff: [], resource: None, .. }"
    );
}
