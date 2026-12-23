//! The library logs what strangers send at `error`, and the state of a ceremony with its challenge
//! at `trace`. None of it may reach the log of the server. A test binary of its own: the subscriber
//! is the one of the whole process, and it listens to everything.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use stuffcloud_core::csrf::Origin;
use stuffcloud_core::passkey::{NewCredential, RelyingParty, SignedCredential};
use stuffcloud_passkey::{Handle, Known, Refusal, Verifier, decode};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Counts the lines and spans it sees and is interested in everything.
struct Counter(Arc<AtomicUsize>);

impl Subscriber for Counter {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        let _before = self.0.fetch_add(1, Ordering::Relaxed);
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, _event: &Event<'_>) {
        let _before = self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

fn bytes(value: &Value) -> Vec<u8> {
    decode(value.as_str().unwrap()).unwrap()
}

#[test]
fn the_library_writes_no_log_line() {
    let lines = Arc::new(AtomicUsize::new(0));
    tracing::subscriber::set_global_default(Counter(Arc::clone(&lines))).unwrap();

    let file: Value = serde_json::from_str(include_str!("vectors/stored-before.json")).unwrap();
    let party = RelyingParty::of(&Origin::parse(b"https://app.example.com").unwrap()).unwrap();
    let verifier = Verifier::new(&party);
    let (mut good, mut refused) = (0, 0);
    for passkey in file["passkeys"].as_array().unwrap() {
        let (stored, made, signed) = (
            &passkey["stored"],
            &passkey["registration"],
            &passkey["login"],
        );
        let made_answer: NewCredential = serde_json::from_value(json!({
            "id": stored["id"],
            "type": "public-key",
            "response": {
                "clientDataJSON": made["client"], "attestationObject": made["object"],
            },
        }))
        .unwrap();
        let signed_answer: SignedCredential = serde_json::from_value(json!({
            "id": stored["id"],
            "type": "public-key",
            "response": {
                "clientDataJSON": signed["client"], "authenticatorData": signed["data"],
                "signature": signed["signature"], "userHandle": stored["user_handle"],
            },
        }))
        .unwrap();
        let known = Known {
            credential_id: bytes(&stored["id"]),
            public_key: bytes(&stored["cose"]),
            counter: 0,
            backup_eligible: stored["backup_eligible"].as_bool().unwrap(),
            user_handle: bytes(&stored["user_handle"]),
        };
        let handle = known.user_handle.as_slice().try_into().unwrap();
        // The right challenge, and one that the library refuses.
        for (create, get) in [
            (bytes(&made["challenge"]), bytes(&signed["challenge"])),
            (vec![0; 32], vec![0; 32]),
        ] {
            let create = create.try_into().unwrap();
            let get = get.try_into().unwrap();
            for verdict in [
                verifier.register(&create, &handle, &made_answer).err(),
                verifier
                    .verify(&get, Handle::Required, &signed_answer, &known)
                    .err(),
            ] {
                match verdict {
                    None => good += 1,
                    Some(Refusal::Challenge | Refusal::Algorithm | Refusal::Malformed) => {
                        refused += 1;
                    }
                    Some(other) => panic!("{other}"),
                }
            }
        }
    }
    assert_eq!((good, refused), (4, 12));
    assert_eq!(lines.load(Ordering::Relaxed), 0);

    // The subscriber does listen.
    tracing::trace!("a line of the test");
    assert_eq!(lines.load(Ordering::Relaxed), 1);
}
