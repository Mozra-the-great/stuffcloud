# ADR 0031: Passkeys (WebAuthn): the library, what a passkey proves, and the last way to log in

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#34](https://github.com/Mozra-the-great/stuffcloud/issues/34) (A-04); fills the
  open points of ADR 0005 (the library) and ADR 0020 (passkeys as first or second factor)

## Context

SPEC 6 wants passkeys beside passwords, TOTP and OIDC. ADR 0005 left the Rust library open: it has to
pass `deny.toml` (licences, no MD5 or SHA-1 crate, no OpenSSL, no known advisory, crates.io only),
build for the static, distroless image and keep the state of a ceremony on the server. The signature
checks are not written here: a home-made verifier is the kind of code that fails silently. ADR 0020
left open what a passkey counts for next to a password, a TOTP code and a step-up.

## Decision

### 1. The library: `passkey-auth`, behind one crate of ours

*Replaced by `webauthn-rs-core` on the same day, see the addendum. The seam described here stays.*

Measured on 2026-12-23 with this repository's `deny.toml`, each candidate in a project of its own:

| Crate | Licence, MSRV | `cargo deny` | Remarks |
|---|---|---|---|
| webauthn-rs 0.6.3 | MPL-2.0, 1.89 | **bans fail**: `md5` and `sha1` through `crypto-glue` | no OpenSSL since 0.6; security audit by a vendor, by far the most users; discoverable login behind a feature, storable ceremony state behind a `danger-` feature |
| webauthn_rp 0.3.0 | MIT/Apache-2.0, 1.86 | **advisories fail** (`rsa` 0.9 and two more) | newer code only in its own git repository, and git sources are refused |
| structured-webauthn 0.1.1 | Apache-2.0, 1.99 | passes | needs a newer toolchain than ours (1.97) |
| **passkey-auth 0.3.2** | MIT/Apache-2.0, 1.89 | **passes** | RustCrypto (`p256`, `ed25519-dalek`, `rsa` 0.10), no C code; tested upstream with the Wycheproof and WebAuthn Level 3 vectors and fuzzed; one maintainer, months old, **no audit** |
| passki 0.5.1 | Apache-2.0, 1.89 | passes | one maintainer, user verification only preferred by default, more surface |
| caden 0.9.0 | MIT/Apache-2.0, 1.88 | passes | describes itself as a portfolio project; user verification and the cross-origin check are opt-in |
| webauthn-kit 1.0.1 | MIT/Apache-2.0, 1.85 | passes | new, no check of `crossOrigin` found |

`passkey-auth` is taken, pinned to the exact version (`=0.3.2`), so an update is a decision and not a
lockfile change. Its source was read completely for this choice. It is used in **one** crate,
`crates/passkey` (`stuffcloud-passkey`), which has our types on its outside, and what the database
keeps (credential id, COSE key, counter, flags) is standard WebAuthn data and not the library's
format. Another library is a change of that crate and of nothing else.

`webauthn-rs` would be the first choice for its audit and its users. It needs exceptions in
`deny.toml` for `md5` and `sha1`, and weakening a gate is the owner's decision (open points).

Algorithms: EdDSA, ES256 and RS256 (keys of 2048 to 4096 bit), offered in this order.

### 2. User verification is always required

Every ceremony asks for it and every answer without it is refused. A passkey therefore proves two
things at once: the device that holds the key, and the PIN, fingerprint or face of the person. The
rest follows from that:

- **Login with a passkey alone is a complete login.** No password, no TOTP code, also when the account
  has an authenticator app. The session is as fresh as after any login.
- **A passkey alone is a complete step-up.**
- **It can also be the second step** after a right password (`passkey` in the `methods` of the 202
  answer).

What an account has to show:

| The account has | Login | Step-up |
|---|---|---|
| a password | password | password |
| password, TOTP | password + code or recovery code | password + code or recovery code |
| password, passkey | passkey; or password + passkey or recovery code | passkey; or password + recovery code |
| password, TOTP, passkey | passkey; or password + code, passkey or recovery code | passkey; or password + code or recovery code |

**A passkey switches the second step on**: otherwise the password would stay a way around the stronger
factor. The first second factor, TOTP or passkey, brings the ten recovery codes, shown once in the
answer that adds it; they go with the last one.

### 3. Adding and removing

- The start of a registration and a removal need a session with a fresh step-up; an API token never
  passes. The end of a registration needs the ceremony, which only that session can have started at
  most five minutes before.
- Both end the other sessions of the account and give the one that asked new tokens (ADR 0020,
  addendum #282).
- **One way to log in stays.** A passkey is not removed when the account has no password and no other
  passkey of the current app address (`409 last-login-method`). The rule is checked in the transaction
  that removes, so parallel requests cannot remove two passkeys that each looked like not the last.
  There is no endpoint that removes a password; one that comes later has to ask the same rule
  (`stuffcloud_core::passkey::keeps_a_login`).
- At most 20 passkeys per account. New passkeys are discoverable (`residentKey: required`), because a
  login names nobody.

### 4. Ceremonies

A challenge is 32 random bytes and is kept in memory with the purpose it was made for: a login, the
second step of one password step, a step-up of one session, or a registration of one session. The
client gets a random token for it, of which the server keeps the SHA-256. A ceremony ends after five
minutes and with its first answer, **also a wrong one**. An answer for another purpose, session or
password step is refused.

Strangers can start logins, so the number is bounded: 64 open ones per client address, 4 per session,
4096 in each of the two tables (logins, sessions). The oldest makes way, first the client's own.
Nothing is written to the database. Under a flood from many addresses a login in progress can lose
its ceremony and has to start again; registrations and step-ups have a table strangers cannot reach.
A restart ends all of them.

### 5. The relying party is the configured app address

The relying party id is the host of `STUFFCLOUD_APP_URL` and the only accepted origin is that address.
No request header plays a part; `crossOrigin` (a page in a frame) is refused.

- **Another port, same host**: the passkeys keep working.
- **Another host**: a browser offers the old passkeys no more. They stay listed with `usable: false`
  and can be removed, they are no way to log in, and they do **not** stop the second step: a changed
  address must not turn accounts back into password-only ones. People log in with the password and a
  recovery code (or a TOTP code) and add new passkeys; the operator helps with `2fa-reset`.
- **An IP address, or `http://` on another host than `localhost`**: browsers offer no WebAuthn there.
  `GET /api/v1/features` says `passkeys: false` and the ceremonies answer `409 passkeys-unavailable`.
- **Development**: `localhost` and `*.localhost` work with `http://` and any port.

### 6. Nothing about accounts leaks

A login takes no name: the options are the same for everybody and list no passkey. The passkeys of an
account are listed for the holder of its password step and for its own session. Every failed login is
one `401` with one text. *Limit:* a stored credential id takes a signature check longer to refuse than
an unknown one. An id is a long random value that only its authenticator and this server know, and it
names no account.

The user handle is 64 random bytes per account, not the id or the name. A login without a name
must carry it and it must match; a ceremony for a known account may leave it out (older security keys
do).

**No attestation** (`none`): stuffcloud has no list of allowed authenticator models to compare it
with, it would tell the operator which device a person has, and synced passkeys do not send one.

### 7. The counter

A counter that does not grow while either side is above 0 means that two devices may hold the key. The
answer is refused, counted (`passkey_counter_regressed`) and written to the audit log every time. The
passkey is not blocked: a stranger with a copy could otherwise lock the owner out, and the owner's next
signature is ahead again. Synced passkeys always send 0; 0 after 0 is right. The counter is compared a
second time in the transaction that stores it.

### 8. Throttles, audit, metrics

A failed login counts for the client address with the password failures. It does not count for the
account: there is nothing to guess, and it would hand a stranger a way to hold the owner back. For the
same reason a passkey works while wrong passwords or codes of others have paused those. A failed
step-up counts for the sessions of the account (ADR 0027). A right passkey clears the wrong codes in
a row (not the cap of a day).

A passkey needs no secret of the server, only the stored public key. So while the server cannot open the
secret of an authenticator app (its secrets key is lost or wrong: `503 second-factor-unavailable`,
[ADR 0020](0020-second-factor-and-step-up.md) addendum, #350), a login, a second step and a step-up with
a passkey work as always, and none of them touches that secret.

Audit, internal ids only: `passkey.added`, `passkey.renamed`, `passkey.removed`, `passkey.login`,
`passkey.step_up`, `passkey.counter_regressed`; and `login.failed` (at most once a minute) when the
passkey was known. Metric reasons: `passkey_failed`, `passkey_counter_regressed`.

### 9. What other events do to passkeys

| Event | Passkeys | Ceremonies |
|---|---|---|
| Password change or reset, change of role | stay | those of the ended sessions and password steps are worthless |
| "Log out everywhere" | stay | those of the ended sessions are worthless |
| `stuffcloud-app 2fa-reset <login>` | **all removed**, also the last way to log in | worthless with the sessions |
| The account is deleted | removed | worthless |

A password reset does not remove passkeys: a person who forgot the password should not lose the
stronger factor, and a reset link alone must not get past the second step. The price is in the
consequences.

### 10. API and command line

A passkey is a resource with a random id as its key: `GET` (list, one), `PUT` (the name, `ETag`,
`If-Match`, `dry_run`) and `DELETE` below `/api/v1/account/passkeys`. It is never created with `PUT`:
that takes the ceremony. The six steps of the ceremonies need a browser by nature and are the
exceptions of the CLI/OpenAPI parity test (ADR 0010). There is no route for the passkeys of others:
an admin who could remove a person's second factor over the network would be a bigger door than the
problem it solves. The operator has `stuffcloud-app passkey list|get|rename|delete` on the host, like
`2fa-reset`; `delete` ends the sessions of the account and keeps the last way to log in.

## Consequences

- Positive: a login that cannot be phished and needs no password; no table on disk a stranger can fill.
- Negative: **the library has no audit and one maintainer.** Contained by the exact pin, the one crate
  around it, a software authenticator in the tests that signs real ceremonies and breaks each rule, and
  a fuzz target. RS256 is covered by the library's own vectors only.
- Negative: somebody who had a fresh session can have added a passkey, and it survives a password reset.
  The owner sees it in the list and removes it; the operator can with `passkey delete` or `2fa-reset`.
- Negative: a changed host of the app address strands every passkey.

## Open points

- ~~Whether `deny.toml` may allow `md5` and `sha1` below `crypto-glue` alone, so that `webauthn-rs`
  can replace `passkey-auth`~~: decided, see the addendum.
- A mail to the owner of an account when a passkey is added, when a mailer is set up.
- The web pages, and the check with a real platform authenticator and a real security key (#34).

## Alternatives considered

- **Our own verifier on `ring`**: CBOR, COSE and signature checks written once and read by nobody.
- **User verification preferred**: a passkey could then be a found security key, so every rule above
  would need a second version.
- **Passkey as second factor only, or a TOTP code after a passkey**: a third proof after two; people
  would keep the weaker way.
- **The password alone keeps working next to a passkey**: the account would be as weak as before.
- **Challenges in the database**: every anonymous request would write; a restart costs only a click.
- **A login name before the passkey**: needs invented passkeys for unknown names to hide which
  accounts exist.
- **Refusing to start with a changed host**: would lock everybody out to protect one way to log in.

## Links

- SPEC 6 (authentication), 10 (API and CLI), 14 (tests); ADR 0005, 0010, 0020, 0023, 0027
- Issues #34, #282, #305, #342
- WebAuthn Level 3, sections 7.1 and 7.2 (the checks of a relying party)

## Addendum: `webauthn-rs-core` replaces `passkey-auth` (2026-12-23, #34)

### Decision

The owner decided the first open point: the checks move to the webauthn-rs project, version 0.6.3, and
`deny.toml` gets the two exceptions this needs. Reasons: the project had an external security audit, it is
the most used WebAuthn library in Rust, and more than one person maintains it. *What the audit does not
say:* its text names SUSE product security, but no version. 0.6 replaced OpenSSL by RustCrypto, so the
audit may be older than the code that checks signatures today.

### `webauthn-rs-core`, not `webauthn-rs`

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

### The library reads more generously than we want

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

### Fewer algorithms: no Ed25519, RSA with 2048 bits only

`webauthn-rs-core` 0.6.3 cannot check Ed25519, and takes RSA keys of 2048 bits only. The offer is
therefore **ES256, then RS256**. This replaces the sentence on algorithms in decision 1.

- Browsers and authenticators can do ES256 nearly everywhere; a security key that prefers Ed25519 makes an
  ES256 key when Ed25519 is not offered.
- **Stored passkeys keep working without a conversion**, as the row is standard WebAuthn data: ES256 and
  RS256 with 2048 bits. A test holds rows that the library before wrote.
- **A stored Ed25519 passkey, or RSA above 2048 bits, no longer logs in**; it is refused as `algorithm` or
  `malformed`. No release had passkeys, so this concerns development instances of #34 only. Security
  keys took Ed25519 there, as it was offered first. Such a passkey is still listed as usable and still
  counts as a way to log in: remove it and add the device again, or use `2fa-reset`.
- We do not check Ed25519 beside the library: that would be the home-made verifier this ADR refuses.

### The two exceptions in `deny.toml`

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

### Consequences

- Positive: the audit and the users of the project; a second reader that disagrees fails closed.
- Negative: about 80 crates more in the lockfile, some of them never built for our targets.
- Negative: no Ed25519 until the library has it. Adding it then is one entry in `ALGORITHMS`.
- The tests hold the vectors of WebAuthn Level 3 (section 16). That closes the gap named in the
  consequences above: RS256 is now covered by a ceremony of our own tests as well.
