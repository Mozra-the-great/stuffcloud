# ADR 0034: The passkey library: `webauthn-rs-core` with a strict reader of our own, ES256 and RS256

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#34](https://github.com/Mozra-the-great/stuffcloud/issues/34) (A-04), by the owner; PR
  [#385](https://github.com/Mozra-the-great/stuffcloud/pull/385)
- Supersedes: the library and the algorithms in decision 1 of [ADR 0031](0031-passkeys.md), what its
  consequences say about them, and its first open point

## Context

ADR 0031 chose `passkey-auth`, because it was the only candidate that passed `deny.toml`. It named
`webauthn-rs` as the first choice for its audit and its users, and left open whether `deny.toml` may allow
`md5` and `sha1` for it: weakening a gate is the owner's decision. The owner allowed it before a release had
passkeys, so the change costs no operator anything.

## Decision

### 1. The library

The checks move to the webauthn-rs project, version 0.6.3, and
`deny.toml` gets the two exceptions this needs. Reasons: the project had an external security audit, it is
the most used WebAuthn library in Rust, and more than one person maintains it. *What the audit does not
say:* its text names SUSE product security, but no version. 0.6 replaced OpenSSL by RustCrypto, so the
audit may be older than the code that checks signatures today.

### 2. `webauthn-rs-core`, not `webauthn-rs`

| We need | `webauthn-rs` | `webauthn-rs-core` |
|---|---|---|
| our own ceremony (32 random bytes, purpose, one use, five minutes) | makes the challenge itself; its state can be kept only behind `danger-allow-state-serialisation` | state can be built from our challenge, no feature |
| a stored row of ours (id, COSE key, counter, flags) | its own passkey type; `danger-credential-internals` opens it | `Credential` has public fields |
| a login that names nobody | feature `conditional-ui` | `authenticate_single_credential` |

So **no `danger-` feature is on.** The core crate has none, but it is the lower layer: its constructor is
called `new_unsafe_experts_only`, and its documentation warns that signatures may change in a minor
version. What that leaves open, and what closes it:

- *The state of a ceremony could be replayed or forged if a client held it.* It never leaves the server:
  `app` keeps challenge and purpose in memory, and `crates/passkey` builds the state of the library when
  the answer is there, for that one call.
- *The policy is a parameter.* It is written in one place: user verification required, no other origin, no
  subdomain, no port, no change of the backup eligibility.
- *An update could change the meaning of a call.* The version is pinned exactly (`=0.6.3`).

### 3. The library reads more generously than we want

`crates/passkey/src/format.rs` reads every answer a second time, strictly. It can only refuse: an answer
passes when both readers accept it. Each line has a test in `crates/passkey/tests/strict/`.

| `webauthn-rs-core` accepts | We refuse |
|---|---|
| an origin that is the same address in other letters (`/` at the end, `:443`, capitals, a path) | everything but the exact text |
| `topOrigin`, `crossOrigin: null` | both |
| bytes after the authenticator data, extension data that is no map | both |
| a credential id of up to 4096 bytes, another id beside the attested one | more than 1023 bytes, another id |
| CBOR with a key twice (the last wins), lengths left open, bytes after the end | all of it |
| P-384 under the number of ES256, a short RSA modulus behind zeros | both |
| attestations of the formats `tpm`, `android-key`, `apple`; `none` with content | all but `none` (empty), `packed`, `fido-u2f` |
| a certificate whose key does not fit `alg`, or that has a compressed key, a longer model number or a subject that is no text | all of it |
| any user handle (it leaves it to the caller) | a wrong one, and none where one is needed |

It also writes what strangers send into the log. Its lines are switched off (`tests/silence.rs`); we log our
own reason.

Where the library is the stricter one, its verdict stands: client data with a byte order mark or with bytes
that are not UTF-8, a malformed `tokenBinding`, known extensions with values of a wrong type. An
attestation certificate with an RSA key is refused as well; no browser sends one when nobody asks for it.
When an answer breaks two rules, the reason in the metric can be another one than before.

### 4. Fewer algorithms: no Ed25519, RSA with 2048 bits only

`webauthn-rs-core` 0.6.3 cannot check Ed25519, and takes RSA keys of 2048 bits only. The offer is
therefore **ES256, then RS256**. This replaces the sentence on algorithms in decision 1 of ADR 0031.

- Browsers and authenticators can do ES256 nearly everywhere; a security key that prefers Ed25519 makes an
  ES256 key when Ed25519 is not offered.
- **Stored passkeys keep working without a conversion**, as the row is standard WebAuthn data: ES256 and
  RS256 with 2048 bits. A test holds rows that the library before wrote.
- **A stored Ed25519 passkey, or RSA above 2048 bits, no longer logs in**; it is refused as `algorithm` or
  `malformed`. No release had passkeys, so this concerns development instances of #34 only. Security
  keys took Ed25519 there, as it was offered first. Such a passkey is still listed as usable and still
  counts as a way to log in: remove it and add the device again, or use `2fa-reset`.
- We do not check Ed25519 beside the library: that would be the home-made verifier ADR 0031 refuses.

### 5. The two exceptions in `deny.toml`

`webauthn-rs-core` depends on `crypto-glue`, a collection of RustCrypto crates, which re-exports `md5` and
`sha1`. No check of a passkey uses either: RS1 (RSA with SHA-1) is refused by the library and is not offered.

- `md5` may come in below `crypto-glue`.
- `sha1` may come in below `crypto-glue`, and below `x509-cert`, which `crypto-glue` brings and which
  depends on `sha1` itself (and below `stuffcloud-core` for TOTP, as before).

cargo-deny looks at the direct parent only. So that this means "below the WebAuthn library" and nothing
wider, the way there is closed too: `x509-cert` only below `crypto-glue`, `crypto-glue` only below
`webauthn-rs-core` and its `webauthn-attestation-ca`, and `webauthn-rs-core` only below
`stuffcloud-passkey`. Tried with a project for each case: `md5` (also renamed), `sha1`, `x509-cert`,
`crypto-glue` or `webauthn-rs-core` as a dependency of another crate fails. A unit test pins the lists. The
gate for our own code (`scripts/ci/check_crypto.py`) is unchanged and allows neither.

**What would let them go:** `crypto-glue` without the two re-exports or with features for them, or a
`webauthn-rs` that depends on the RustCrypto crates directly. Look at it with every update of the pin; then
the exceptions and the bans of this section go away together.

## Consequences

- Positive: the audit and the users of the project; a second reader that disagrees fails closed.
- Negative: about 80 crates more in the lockfile, some of them never built for our targets.
- Negative: no Ed25519 until the library has it. Adding it then is one entry in `ALGORITHMS`.
- The tests hold the vectors of WebAuthn Level 3 (section 16). That closes the gap named in the
  consequences of ADR 0031: RS256 is now covered by a ceremony of our own tests as well.

## Open points

- A check with a real platform authenticator and a real security key (#34).

## Alternatives considered

- **Stay with `passkey-auth`**: Ed25519 and longer RSA keys, no exception in `deny.toml`; but no audit at
  all and one maintainer.
- **`webauthn-rs`, the upper crate**: two `danger-` features (decision 2).
- **Passkeys off until a library without a drawback exists**: no date for that.

## Links

- SPEC 6 (authentication), 14 (tests); ADR 0005, 0020, 0031
- Issue #34, PRs #360 and #385

## Addendum 2026-12-23: a passkey we cannot check is not usable (#400)

Decision 4 said that a stored passkey with Ed25519 (or RSA above 2048 bits) is still listed as usable and still counts as a way to
log in. Both are now told truthfully: `usable` is `false`, the web page says why, and the rule of the last way to log in does not
count it. The browser is not told about it either, neither to sign with it nor to leave its device out of a registration, so the device can
be added again at once. It keeps the second step on, as a passkey of another address does (ADR 0031, decision 5).

The key itself decides (`stuffcloud_passkey::can_check`, the reader that a login uses), not a stored flag: when a later version of the
library can check Ed25519, such a passkey works again.
