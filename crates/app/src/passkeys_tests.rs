//! Tests of [`crate::passkeys`]; the routes are tested end to end in `tests/integration`.

use super::*;

fn passkeys(address: &str) -> Passkeys {
    Passkeys::new(&Origin::parse(address.as_bytes()).unwrap())
}

fn stored(rp_id: &str) -> Passkey {
    Passkey {
        id: 1,
        user_id: 2,
        public_id: PasskeyId::from_bytes([0x0f; 16]),
        credential_id: vec![1, 2, 3],
        public_key: vec![4],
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
    let both = [stored("app.example.com"), stored("old.example.com")];
    let told = references(&both, "app.example.com");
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
