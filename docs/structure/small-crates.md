# The small crates

## `crates/mail`

Optional mailer, delivery side (lettre); ADR 0015.

- `src/message.rs`: the message, injection-proof
- `src/smtp.rs`: STARTTLS/TLS with rustls + ring, system roots; ring has no post-quantum key exchange and stays on
  purpose, ADR 0015 addendum 2026-12-09; never call the deprecated `ring::default_provider()`
- `src/transport.rs`: `Transport` seam, errors without server text, `Recording` for tests
- `tests/transport/`: the transport against fake SMTP servers

## `crates/oidc`

Check of what an OpenID provider answers (ADR 0043). `jsonwebtoken` checks the signature only. No connection, clock,
randomness or storage.

- `src/json.rs`: strict JSON: one document, no name twice
- `src/keys.rs`: keys
- `src/provider.rs`: discovery
- `src/request.rs`: the texts of the two requests
- `src/token.rs`: ID token
- `tests/checks.rs`: the checks against the software provider
- `tests/provider/`: software provider

## `crates/passkey`

Check of WebAuthn answers: `webauthn-rs-core` behind one seam, plus a strict reader of our own; ADR 0031, ADR 0034. No
clock, randomness or storage.

- `src/format.rs`: the strict reader; an answer passes only when both readers accept it
- `src/lib.rs`: the seam, the one place that knows the library
- `tests/authenticator/`: software authenticator, shared with app
- `tests/ceremonies.rs`: ceremonies of the software authenticator
- `tests/silence.rs`: what the library logs
- `tests/strict/`: what the library accepts and we do not
- `tests/vectors/`: test vectors of the WebAuthn specification, passkeys as stored before

## `crates/storage`

Files of hosted sites (ADR 0048).

- `src/backend.rs`: the trait `StorageBackend`: drafts, publish, limits
- `src/error.rs`: what can go wrong
- `src/fs/`: the file system
- `src/fs/folder.rs`: the only place that touches the disk, opens names relative to directory handles and never through
  a link
- `src/fs/mod.rs`: drafts, the swap, recovery, trash
- `src/fs/tree.rs`: walks
- `src/fs/upload.rs`: one file on its way in
- `src/fs_tests.rs`: crashes and fails every single step
- `src/index.rs`: name collisions, usage
- `src/key.rs`: the names of trees: sites and drafts
- `src/usage.rs`: what a tree uses and may use
- `tests/contract/`: the suite for every backend
- `tests/filesystem.rs`: runs both suites on the file system
- `tests/hostile/`: planted links, pipes, races
