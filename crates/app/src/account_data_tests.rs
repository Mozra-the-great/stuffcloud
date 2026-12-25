//! Unit tests of the copy of an account: whose event a row is, the text in pieces, and a transfer that ends
//! well only after its last piece. The document as a client gets it: `tests/integration/account_data.rs`.

use stuffcloud_db::store::WriteContext;

use super::*;
use crate::state::tests::state;

const NOW: i64 = 1_800_000_000_000;

fn row(actor: Option<&str>, kind: &str, key: &str) -> AuditEntry {
    AuditEntry {
        id: 1,
        at: NOW,
        actor: actor.map(str::to_owned),
        action: "user.role_changed".to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        category: "security".to_owned(),
        before: Some("user".to_owned()),
        after: Some("admin".to_owned()),
    }
}

#[test]
fn an_event_says_who_but_never_which_other_account() {
    for (who, by) in [
        (None, ExportedActor::Server),
        (Some("user:7"), ExportedActor::Account),
        (Some("user:7/token:3"), ExportedActor::ApiToken),
        (Some("user:7/provider"), ExportedActor::Provider),
        (Some("user:70/provider"), ExportedActor::SomebodyElse),
        // Neither a longer number nor the token of another account is the own one.
        (Some("user:70"), ExportedActor::SomebodyElse),
        (Some("user:70/token:3"), ExportedActor::SomebodyElse),
        (Some("user:1"), ExportedActor::SomebodyElse),
    ] {
        assert_eq!(event(7, row(who, "user", "7")).unwrap().by, by, "{who:?}");
    }
    assert_eq!(
        event(7, row(Some(&session_actor(7)), "user", "7"))
            .unwrap()
            .by,
        ExportedActor::Account
    );
}

#[test]
fn an_event_shows_the_values_only_of_the_own_account() {
    let own = event(7, row(Some("user:1"), "user", "7")).unwrap();
    assert_eq!(own.before.as_deref(), Some("user"));
    assert_eq!(own.after.as_deref(), Some("admin"));
    // What an admin did to somebody else, and a thing with the same number.
    for (kind, key) in [("user", "8"), ("session", "7")] {
        let other = event(7, row(Some("user:7"), kind, key)).unwrap();
        assert_eq!((other.before, other.after), (None, None), "{kind} {key}");
    }
    let text = serde_json::to_string(&event(7, row(None, "user", "812345")).unwrap()).unwrap();
    assert!(!text.contains("812345"), "{text}");
}

fn context() -> WriteContext {
    WriteContext {
        now: NOW,
        actor: None,
        dry_run: false,
    }
}

/// A state with the person `alice`, and the copy of the account.
fn started() -> (AppState, Pieces) {
    let state = state();
    let db = state.database();
    let _alice = db
        .create_user("alice", UserKind::Person, Role::User, None, NOW)
        .unwrap();
    let pieces = begin_for(&db, "alice", &context()).unwrap();
    (state, pieces)
}

#[test]
fn the_pieces_are_one_document() {
    let (state, mut pieces) = started();
    let mut text = String::new();
    while let Piece::Text(piece) = pieces.next_piece(&state.database()).unwrap() {
        text.push_str(&piece);
    }
    assert_eq!(pieces.next_piece(&state.database()).unwrap(), Piece::End);
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(document["format"], EXPORT_FORMAT);
    assert_eq!(document["profile"]["login"], "alice");
    assert_eq!(document["audit_log"][0]["action"], "user.exported");
}

#[test]
fn only_a_person_has_a_copy() {
    let state = state();
    let db = state.database();
    let _robot = db
        .create_user("robot", UserKind::Service, Role::User, None, NOW)
        .unwrap();
    for name in ["robot", "nobody", "NOT A LOGIN"] {
        let refused = begin_for(&db, name, &context()).unwrap_err();
        assert_eq!(refused.kind(), ProblemKind::NotFound);
        assert_eq!(
            refused.body().detail.as_deref(),
            Some(format!("no person has the login name {name:?}").as_str())
        );
    }
    assert_eq!(
        begin(&db, 99, &context()).unwrap_err().kind(),
        ProblemKind::NotFound
    );
}

async fn read(body: Body) -> Result<Vec<u8>, axum::Error> {
    axum::body::to_bytes(body, usize::MAX)
        .await
        .map(|bytes| bytes.to_vec())
}

#[tokio::test]
async fn a_transfer_ends_well_only_after_its_last_piece() {
    for (word, whole) in [(true, true), (false, false)] {
        let (client, pieces) = mpsc::channel(3);
        client.send(Sent::Data("a".into())).await.unwrap();
        client.send(Sent::Data("b".into())).await.unwrap();
        if word {
            client.send(Sent::End).await.unwrap();
        }
        drop(client);
        let read = read(Body::from_stream(Transfer {
            pieces,
            over: false,
        }))
        .await;
        assert_eq!(read.is_ok(), whole);
        if let Ok(bytes) = read {
            assert_eq!(bytes, b"ab");
        }
    }
    assert_eq!(BrokenOff.to_string(), "the copy of the account broke off");
}

#[tokio::test]
async fn a_client_that_takes_nothing_gets_a_broken_copy() {
    let (state, pieces) = started();
    let whole = body(|client| send(state, pieces, client, STALLED));
    let bytes = read(whole).await.unwrap();
    let _document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

    let (state, pieces) = started();
    let stalled = body(|client| send(state, pieces, client, Duration::from_millis(20)));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(read(stalled).await.is_err());
    assert_eq!(STALLED, Duration::from_secs(30));
}
