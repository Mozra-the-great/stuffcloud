//! Tests of what the app keeps about logins through the provider. The whole flow against a provider is in
//! `tests/integration/oidc.rs`.

use std::net::{IpAddr, Ipv4Addr};

use proptest::prelude::*;
use serde_json::json;

use super::*;
use crate::config::MapEnvironment;

fn client(last: u8) -> Bucket {
    Bucket::of(IpAddr::V4(Ipv4Addr::new(192, 0, 2, last)))
}

fn token(number: usize) -> Token {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&u64::try_from(number).unwrap().to_le_bytes());
    Token::from_bytes(bytes)
}

fn starter(user_id: i64, session_id: i64) -> Starter {
    Starter {
        user_id,
        session_id,
    }
}

fn begun(number: usize, started_at: i64) -> Begun {
    Begun {
        state: token(number),
        flow: Flow {
            nonce: token(1000),
            verifier: token(2000),
            started_at,
            etag: number.to_string(),
        },
    }
}

fn somebody() -> Person {
    Person {
        subject: "canary-subject".to_owned(),
        role: None,
        proven_at: None,
        username: Some("canary-name".to_owned()),
        email: None,
    }
}

const BROWSER: usize = 77;

#[test]
fn the_numbers_of_the_design() {
    assert_eq!(KNOWN_FOR_MS, 3_600_000);
    assert_eq!(FAILED_FOR_MS, 15_000);
    assert_eq!(KEYS_EVERY_MS, 60_000);
    assert_eq!((MAX_ANSWER, MAX_KEY_SET), (65_536, 262_144));
    assert_eq!(CAPACITY, 4096);
    assert_eq!(LOGIN_SHARES[0].1, 64);
}

#[test]
fn a_span_starts_now_and_not_in_the_future() {
    for (now, expected) in [(99, false), (100, true), (109, true), (110, false)] {
        assert_eq!(within(100, now, 10), expected, "{now}");
    }
}

#[test]
fn a_login_is_taken_once_and_by_its_browser() {
    let flows = Flows::with_capacity(8);
    let browser = token(BROWSER);
    for number in 1..=3 {
        flows.open_login(begun(number, 0), &browser, client(1));
    }
    assert!(flows.take_login(&token(9), Some(&browser), 0).is_none());
    let flow = flows.take_login(&token(2), Some(&browser), 0).unwrap();
    assert_eq!(flow.etag, "2");
    assert!(flows.take_login(&token(2), Some(&browser), 0).is_none());
    // The wrong browser uses it up.
    for other in [Some(token(78)), None] {
        flows.open_login(begun(4, 0), &browser, client(1));
        assert!(flows.take_login(&token(4), other.as_ref(), 0).is_none());
        assert!(flows.take_login(&token(4), Some(&browser), 0).is_none());
    }
    assert_eq!(flows.len(), [2, 0, 0]);
}

#[test]
fn everything_ends_after_ten_minutes() {
    for (now, open) in [
        (99, false),
        (100, true),
        (100 + FLOW_TTL_MS - 1, true),
        (100 + FLOW_TTL_MS, false),
    ] {
        let flows = Flows::with_capacity(8);
        let browser = token(BROWSER);
        flows.open_login(begun(1, 100), &browser, client(1));
        flows.open_in_session(begun(2, 100), InSession::Link, starter(1, 7), &[7]);
        let etag = "e".to_owned();
        flows.open_name(
            &token(3),
            pending(somebody(), &browser, etag),
            client(1),
            100,
        );
        assert_eq!(flows.len(), [1, 1, 1]);
        assert_eq!(flows.sweep(now), if open { 0 } else { 3 }, "{now}");
        let login = flows.take_login(&token(1), Some(&browser), now);
        let link = flows.take_in_session(&token(2), InSession::Link, starter(1, 7), now);
        let name = flows.take_name(&token(3), Some(&browser), now);
        assert_eq!(login.is_some(), open, "{now}");
        assert_eq!(link.is_some(), open, "{now}");
        assert_eq!(name.is_some(), open, "{now}");
    }
}

#[test]
fn what_a_session_began_is_for_that_session_and_that_purpose() {
    let owner = starter(1, 7);
    for (kind, by, right) in [
        (InSession::Link, owner, true),
        (InSession::StepUp, owner, false),
        (InSession::Link, starter(1, 8), false),
        (InSession::Link, starter(2, 7), false),
    ] {
        let flows = Flows::with_capacity(8);
        flows.open_in_session(begun(1, 0), InSession::Link, owner, &[7, 8]);
        let taken = flows.take_in_session(&token(1), kind, by, 0);
        assert_eq!(taken.is_some(), right, "{kind:?} {by:?}");
        assert_eq!(flows.len(), [0, 0, 0]);
    }
}

#[test]
fn sessions_that_ended_leave_nothing_and_others_stay() {
    let flows = Flows::with_capacity(64);
    flows.open_in_session(begun(1, 0), InSession::Link, starter(1, 7), &[7]);
    flows.open_in_session(begun(2, 0), InSession::Link, starter(2, 9), &[9]);
    // Session 7 of account 1 is over; 9 is not one of its sessions, but not its business either.
    flows.open_in_session(begun(3, 0), InSession::Link, starter(1, 8), &[8]);
    assert_eq!(flows.len(), [0, 2, 0]);
    // One session has four places.
    for number in 4..10 {
        flows.open_in_session(begun(number, 0), InSession::StepUp, starter(1, 8), &[8]);
    }
    assert_eq!(flows.len(), [0, 5, 0]);
}

/// Two that begin at the same moment may reach the table in the other order.
#[test]
fn a_login_does_not_drop_one_that_began_a_moment_later() {
    let flows = Flows::with_capacity(8);
    let browser = token(BROWSER);
    flows.open_login(begun(1, 1001), &browser, client(1));
    flows.open_login(begun(2, 1000), &browser, client(2));
    flows.open_in_session(begun(3, 1001), InSession::Link, starter(1, 7), &[7]);
    flows.open_in_session(begun(4, 1000), InSession::StepUp, starter(2, 8), &[8]);
    assert_eq!(flows.len(), [2, 2, 0]);
    for number in [1, 2] {
        let login = flows.take_login(&token(number), Some(&browser), 1001);
        assert!(login.is_some(), "{number}");
    }
    let link = flows.take_in_session(&token(3), InSession::Link, starter(1, 7), 1001);
    assert!(link.is_some());
    // The older ones still make room at the end of their time, and not before.
    for (now, left) in [(1000 + FLOW_TTL_MS - 1, 2), (1000 + FLOW_TTL_MS, 1)] {
        let flows = Flows::with_capacity(8);
        flows.open_login(begun(1, 1000), &browser, client(1));
        flows.open_login(begun(2, now), &browser, client(2));
        assert_eq!(flows.len(), [left, 0, 0], "{now}");
    }
}

#[test]
fn a_ticket_works_for_five_names() {
    let flows = Flows::with_capacity(2);
    let browser = token(BROWSER);
    let who = || pending(somebody(), &browser, "e".to_owned());
    flows.open_name(&token(1), who(), client(1), 5);
    for left in (1..=MAX_NAME_TRIES).rev() {
        let tried = flows.take_name(&token(1), Some(&browser), 5).unwrap();
        assert_eq!(tried.pending().tries, left);
        assert_eq!(tried.pending().person, somebody());
        flows.put_name_back(tried);
    }
    assert!(flows.take_name(&token(1), Some(&browser), 5).is_none());
    // Its age stays: put back later, it still ends ten minutes after the login.
    flows.open_name(&token(2), who(), client(1), 5);
    let tried = flows.take_name(&token(2), Some(&browser), 6).unwrap();
    flows.put_name_back(tried);
    let late = 5 + FLOW_TTL_MS;
    assert!(flows.take_name(&token(2), Some(&browser), late).is_none());
    // Another browser uses it up; and there is no way back into a full table.
    flows.open_name(&token(3), who(), client(1), 5);
    assert!(flows.take_name(&token(3), Some(&token(78)), 5).is_none());
    flows.open_name(&token(4), who(), client(1), 5);
    let tried = flows.take_name(&token(4), Some(&browser), 5).unwrap();
    flows.open_name(&token(5), who(), client(2), 5);
    flows.open_name(&token(6), who(), client(3), 5);
    flows.put_name_back(tried);
    assert_eq!(flows.len(), [0, 0, 2]);
    assert!(flows.take_name(&token(4), Some(&browser), 5).is_none());
}

/// ADR 0045: nothing the account began, and no other way for the person to a new one, outlives it.
#[test]
fn a_deleted_account_loses_what_it_began() {
    let flows = Flows::with_capacity(8);
    let browser = token(BROWSER);
    flows.open_login(begun(1, 0), &browser, client(1));
    flows.open_in_session(begun(2, 0), InSession::Link, starter(1, 7), &[7]);
    flows.open_in_session(begun(3, 0), InSession::StepUp, starter(1, 7), &[7]);
    flows.open_in_session(begun(4, 0), InSession::StepUp, starter(2, 8), &[8]);
    let other = Person {
        subject: "canary-other".to_owned(),
        ..somebody()
    };
    for (number, person) in [(5, somebody()), (6, other), (7, somebody())] {
        let waits = pending(person, &browser, "e".to_owned());
        flows.open_name(&token(number), waits, client(1), 0);
    }
    let identity = |subject: &str| LinkedIdentity {
        issuer: "https://login.example.com/".to_owned(),
        subject: subject.to_owned(),
        created_at: 0,
        last_login_at: None,
    };
    // An account without an identity takes nobody's choice of a name away.
    flows.forget_account(3, &[]);
    assert_eq!(flows.len(), [1, 3, 3]);
    flows.forget_account(1, &[identity("canary-old"), identity("canary-subject")]);
    assert_eq!(flows.len(), [1, 1, 1]);
    assert!(flows.take_name(&token(6), Some(&browser), 0).is_some());
    let step_up = flows.take_in_session(&token(4), InSession::StepUp, starter(2, 8), 0);
    assert!(step_up.is_some());
}

/// The oldest goes first, so somebody who tries names again and again does not outlast the others.
#[test]
fn a_ticket_that_was_put_back_keeps_its_place() {
    let browser = token(BROWSER);
    for tried in 1..=3 {
        let flows = Flows::with_capacity(3);
        let open = |number: usize, at: i64| {
            let who = pending(somebody(), &browser, "e".to_owned());
            let last = u8::try_from(number).unwrap();
            flows.open_name(&token(number), who, client(last), at);
        };
        for (number, at) in [(1, 10), (2, 20), (3, 30)] {
            open(number, at);
        }
        let taken = flows.take_name(&token(tried), Some(&browser), 30).unwrap();
        flows.put_name_back(taken);
        open(4, 40);
        // 1 is the oldest, whichever was put back.
        for (number, there) in [(1, false), (2, true), (3, true), (4, true)] {
            let found = flows.take_name(&token(number), Some(&browser), 40);
            assert_eq!(found.is_some(), there, "{number} after {tried}");
        }
    }
}

proptest! {
    /// However many begin, the tables stay within their size, and those of sessions are never touched.
    #[test]
    fn strangers_fill_only_their_own_table(clients in proptest::collection::vec(any::<u8>(), 0..200)) {
        let flows = Flows::with_capacity(16);
        flows.open_in_session(begun(9999, 0), InSession::Link, starter(1, 7), &[7]);
        let browser = token(BROWSER);
        for (number, last) in clients.iter().enumerate() {
            flows.open_login(begun(number, 0), &browser, client(*last));
        }
        prop_assert_eq!(flows.len(), [clients.len().min(16), 1, 0]);
        // The newest is there.
        if let Some(newest) = clients.len().checked_sub(1) {
            prop_assert!(flows.take_login(&token(newest), Some(&browser), 0).is_some());
        }
        prop_assert!(flows.take_in_session(&token(9999), InSession::Link, starter(1, 7), 0).is_some());
    }
}

fn setup_with(client_secret: &serde_json::Value) -> Setup {
    let oidc: Oidc = serde_json::from_value(json!({
        "name": "Login", "issuer": "https://id.example.com", "client_id": "stuffcloud",
        "client_secret": client_secret, "scopes": [], "provisioning": "create",
        "groups_claim": null, "roles": [],
    }))
    .unwrap();
    Setup {
        issuer: oidc.issuer_url().unwrap(),
        oidc,
        etag: "e".to_owned(),
        stored: None,
    }
}

#[test]
fn a_client_secret_that_is_missing_is_named_and_not_shown() {
    let env = MapEnvironment::default().with("STUFFCLOUD_SECRET_OIDC", "canary-secret");
    let vault = Vault::without_key();
    let read = |field: serde_json::Value| {
        let setup = setup_with(&field);
        let blocked = setup.blocked(&vault).is_some();
        let secret = setup.client_secret(&vault, &env);
        let secret = secret.map(|secret| secret.map(|secret| secret.expose().to_owned()));
        (blocked, secret.map_err(|error| error.to_string()))
    };
    assert_eq!(read(json!(null)), (false, Ok(None)));
    let right = json!({"ref": "STUFFCLOUD_SECRET_OIDC"});
    assert_eq!(read(right), (false, Ok(Some("canary-secret".to_owned()))));
    let (blocked, missing) = read(json!({"ref": "STUFFCLOUD_SECRET_OTHER"}));
    assert!(!blocked && missing.unwrap_err().contains("STUFFCLOUD_SECRET_OTHER"));
    let (blocked, broken) = read(json!({"stored": true}));
    assert!(blocked);
    assert!(
        broken
            .unwrap_err()
            .starts_with("the stored client secret is unavailable: ")
    );
}

#[test]
fn trouble_is_told_in_our_own_words() {
    for (trouble, text) in [
        (Trouble::from(CallError::Tls), "provider_tls"),
        (
            Trouble::Keys,
            "the key set of the provider has no key that can be used",
        ),
    ] {
        assert_eq!(trouble.to_string(), text);
    }
    let discovery = Provider::read(b"{}", &setup_with(&json!(null)).issuer).unwrap_err();
    assert_eq!(
        Trouble::Discovery(discovery).to_string(),
        discovery.to_string()
    );
    assert_ne!(discovery.to_string(), "");
}

/// #448: a refusal is about the code only when the provider says so.
#[test]
fn a_refusal_of_the_token_endpoint_is_about_the_code_or_about_us() {
    for (status, error, about) in [
        (400, "invalid_grant", Ok("invalid_grant")),
        (401, "invalid_grant", Ok("invalid_grant")),
        (400, "invalid_request", Ok("invalid_request")),
        (401, "invalid_client", Err("invalid_client")),
        (400, "invalid_client", Err("invalid_client")),
        (400, "unauthorized_client", Err("unauthorized_client")),
        (401, "unauthorized_client", Err("unauthorized_client")),
        (400, "unsupported_grant_type", Err("unsupported_grant_type")),
        (400, "invalid_scope", Err("invalid_scope")),
        (401, "access_denied", Err("invalid_client")),
        (400, "access_denied", Err("provider_status")),
        (402, "", Err("provider_status")),
        (429, "slow down", Err("provider_status")),
    ] {
        let body = json!({ "error": error }).to_string();
        assert_eq!(
            token_refusal(status, body.as_bytes()),
            about,
            "{status} {error}"
        );
    }
    assert_eq!(token_refusal(401, b"<html>"), Err("invalid_client"));
    assert_eq!(token_refusal(403, b""), Err("provider_status"));
}

#[test]
fn debug_output_shows_nobody() {
    let sso = SingleSignOn::default();
    let browser = token(BROWSER);
    let who = pending(somebody(), &browser, "e".to_owned());
    let shown = format!("{sso:?} {who:?} {:?}", begun(1, 0));
    assert!(shown.contains("flows: [0, 0, 0]"));
    assert!(shown.contains("Person { .. }"));
    assert!(!shown.contains("canary"));
    for number in [1, 1000, 2000, BROWSER] {
        assert!(!shown.contains(&token(number).to_hex()), "a token is shown");
    }
}
