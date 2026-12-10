# ADR 0020: Second factor: TOTP, recovery codes and step-up re-authentication

- Status: Accepted
- Date: 2026-12-09
- Decided in: issue [#35](https://github.com/Mozra-the-great/stuffcloud/issues/35) (A-05),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication)
- Supersedes: nothing. It extends [ADR 0005](0005-auth-model.md) (auth model, local accounts) and
  applies the central authorisation of its A-07 addendum to a new kind of requirement.

## Context

Local accounts have a password only. A-05 adds a second factor that works without a hardware key or
an identity provider: an authenticator app (TOTP, RFC 6238), recovery codes for the day the phone is
gone, and a way to ask for the password again before an operation that changes how the account is
protected (step-up). Three questions are expensive to reverse: how the TOTP secret is kept, what
the login looks like to a client and to an attacker, and where "the person must have confirmed the
password just now" is decided. The secret store of #152 (secret references) does not exist yet, so
the first question cannot lean on it.

## Decision

1. **TOTP as every authenticator app does it.** HMAC-SHA1 (RFC 4226, 6238), 6 digits, 30 second
   steps, a 160-bit random secret from the operating system's CSPRNG, shown once as base32 and as an
   `otpauth://totp/...` URI (issuer: the host of the app address; account: the login name; both
   percent-encoded). A code is accepted for the current step and one step either way (clock drift),
   compared in constant time. Other algorithms and digit counts are not offered: apps ignore them
   for the Key URI Format and SHA-1 is what they all compute.
2. **SHA-1 is allowed in exactly one place.** HMAC does not depend on the collision resistance that
   SHA-1 lacks, and an RFC 6238 code cannot be computed with anything else. The new `sha1` pattern of
   `scripts/ci/check_crypto.py` lists the one call site (`crates/core/src/totp.rs`, a type alias,
   two hits) and the two manifests that may depend on the `sha1` crate (`SHA1_MANIFESTS`); every
   other use, and MD5, MD4 and the legacy `sha-1`/`sha1_smol` crates, still fail the gate and have
   no allowlist. A listed entry that goes away fails the gate too. Crates: `hmac` 0.13 and `sha1`
   0.11 (both MIT or Apache-2.0, RustCrypto), `default-features = false`.
3. **A code works once.** The credential stores the time step of the last code it accepted
   (`credentials.last_step`); a code is accepted only for a later step. The comparison and the
   update are one `UPDATE ... WHERE last_step < ?` in the write transaction that checks the code,
   so two parallel requests with the same code cannot both pass. The code that confirmed the
   enrolment counts as used.
4. **Secret at rest: base32 text in the database, not encrypted (until #152).** The server has to
   know the secret to check a code, so it cannot be hashed. Encrypting it with a key that sits next
   to the database (same volume, same process, same backup) protects against nothing that matters:
   whoever reads the file reads the key, and the usual leak (a copied database or backup) usually
   takes both. The secret is therefore protected like the other rows of that file: the file's
   permissions, the volume, the backup policy of the operator (SPEC 11 says it: a backup holds the
   TOTP secrets and must be protected like the database). The secret never leaves the
   enrolment answer: no endpoint, audit row, log line, metric or error returns or contains it, and
   `Debug` of `Secret`, `Code` and `RecoveryCode` print a placeholder. When #152 brings the
   optional `STUFFCLOUD_SECRETS_KEY_FILE` (ADR 0010 addendum: a key apart from the database backup),
   the `data` column gets a prefix naming the scheme, a migration encrypts the existing rows with
   the active key and `secrets rewrap` rotates them; nothing else changes.
5. **Enrolment has two steps.** `POST /account/totp` stores a *pending* secret and answers with it
   once (a second call replaces a pending one; an active one answers 409). Logging in does not ask
   for a code until `POST /account/totp/confirm` has seen a valid code of the app: a typo while
   scanning cannot lock the person out. Confirming activates the credential, makes the ten
   recovery codes and ends every other session of the account (a stolen session must not outlive
   the protection). Removing an active credential does the same.
6. **Recovery codes: ten, 80 random bits each, shown once.** Written `ABCD-EFGH-IJKL-MNOP`
   (base32, case, spaces and hyphens ignored on input). Stored as a domain-separated SHA-256 (no
   salt or stretching is needed at 80 bits, as for the 256-bit tokens of A-02; the gate lists the
   call site). A code is used by setting `used_at` in one statement that matches only an unused
   row, so it works once; each use is audited (`recovery_code.used`) and the answer to a login
   says how many are left (the state endpoint always does). `POST /account/recovery-codes`
   replaces the set in one transaction: every old code, used or not, stops working.
7. **The login has a pending state.** A right password for an account with an active second factor
   answers `202` with `{second_factor_required: true, challenge, expires_at, methods}` and starts
   no session. The challenge is a 256-bit random token stored as a SHA-256, valid 5 minutes, ended
   by 5 wrong codes or one right one, at most 5 open per account (the oldest makes way). The second
   step, `POST /auth/login/second-factor` with the challenge and a six-digit code or a recovery
   code, starts the session exactly like the password login (the presented session ends: no
   fixation). Every failure of the second step (a wrong code, an unknown, used up or expired
   challenge) is the same `401 invalid-credentials`.
8. **No new enumeration.** The `202` appears only after the password was right, so it tells nobody
   who has a second factor unless they know the password already. Unknown accounts, service
   accounts, accounts without a password and wrong passwords still get the one 401 after the same
   work.
9. **Throttling.** The second step reserves the client address and the account's id in the same
   tables as the password step (A-03: 20 free failures per address, 10 per account, then waits
   doubling to 15 minutes). The password step *refunds* the attempt when the password was right
   and a second factor is due: it books neither a failure nor a success, so a login that stops
   at the challenge neither clears the account's failures nor makes the address "known" (the
   30-day exemption of the account rule is never granted by a password alone). Wrong codes count
   as failures, a completed login is the success: it forgets the account's failures and makes the
   address known for the account's id and for both names the person may type (login name and
   e-mail address), exactly as a login without a second factor does, so an attacker who trips the
   account rule cannot lock out a known address of a 2FA account (the second step honours the
   same "no exemption behind an unlisted proxy" flag). Guessing a six-digit code costs the same as
   guessing a password, and knowing the password gives no extra tries. Enrolment confirmation and
   step-up use the same reservation.
10. **Step-up is a requirement of the route, decided in one place.** `Requirement::StepUp(permission)`
    next to `Permit` and `Session` in `stuffcloud_core::policy`, declared in the route table of
    `crates/app/src/server.rs` and rendered in `docs/api/permissions.md` (`... with step-up`). A
    session is *fresh* when it was created, or last stepped up, less than 5 minutes ago
    (`second_factor::fresh_until`, the later of `created_at` and `sessions.stepped_up_at`); the
    login itself is a proof, so a person who has just logged in is not asked again. `decide`
    refuses in this order: not logged in (401), a token (403: a token never steps up, there is no
    password to give), a service account, a role without the permission (403 `forbidden`), and only
    then a stale session (403 `step-up-required`), so the age of a session is never revealed to a
    caller who could not do the operation anyway. A handler never checks freshness itself. `POST
    /auth/step-up` takes the password and, when the account has an active second factor, a code or
    a recovery code (a missing one is a field error and no failure is booked), marks the session
    and answers until when it counts. The refusals are counted and audited like every other one
    (`step_up_required`). Routes that need it: managing the second factor (`POST` and `DELETE
    /account/totp`, `POST /account/recovery-codes`) and the existing password change
    (`POST /account/password`). Change e-mail and delete account do not exist yet; they declare
    `StepUp` when they arrive. Admin reset links keep their A-03 rule (an admin account gets
    none through the API): step-up would not help against a stolen admin token, which can never
    pass it anyway.
11. **The break-glass path is the host.** `stuffcloud-app 2fa-reset <login>` removes the
    credential, the recovery codes and the challenges of an account, ends all its sessions and
    audits `totp.reset_by_operator` without an actor, like `reset-link`; `2fa-status <login>`
    prints the state. A password reset does not touch the second factor: an attacker with the
    mailbox still needs the code.
12. **API and CLI.** Every action has an endpoint (`docs/api/openapi.json`, generated client). The
    host commands are the CLI of this phase; the `cli` crate with full parity comes later and
    lists the enrolment ceremony (scanning a QR code with a phone) and the confirmation as steps that
    need a person with a device, exactly like the WebAuthn ceremony. The web UI is #141.

## Consequences

- Positive: a second factor with no new service; the secret is shown once and no code works twice;
  the age of a session is decided by one rule and tested in one matrix; the login flow adds no
  oracle; recovery needs only the host's shell.
- Negative: the TOTP secret is readable by anyone who can read the database or a backup (point 4);
  a person who loses the app and the recovery codes needs the operator; SHA-1 appears in the
  dependency tree (gate-limited); five minutes of freshness after a login also apply to a stolen
  fresh session (the factor that matters is the one that created it); throttles are in memory, so
  a restart forgets the failures, as for passwords (A-03).
- Accounts without a password (the identity provider of A-06) cannot step up here; A-06 defines
  their re-authentication with the provider.

## Open points

- Encrypting the secret when #152 gives a key outside the data directory (point 4).
- Passkeys (A-04) as a second or first factor and their place in `StepUp`.
- `stuffcloud` CLI commands for the API operations (the `cli` crate) and the web pages (#141).

## Alternatives considered

- **Encrypt the secret with a key from the environment now**: no protection against the likely leak
  (a copied database next to its `.env`) and a migration burden later; rejected until #152.
- **Hash the recovery codes with Argon2id**: pointless at 80 random bits and slows the one request
  that a person with no phone is making.
- **Step-up per request (password in the body of each sensitive call)**: every handler would need
  the password flow and its throttles; a central, time-limited mark is one rule and one test.
- **Counting only `stepped_up_at`, not the login, as fresh**: a person who just logged in would be
  asked for the password again immediately.
- **Locking the account after N wrong codes**: a lockout is a denial of service for the real owner
  (A-03 chose backoff for the same reason).

## Links

- [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [ADR 0005](0005-auth-model.md), issue
  [#35](https://github.com/Mozra-the-great/stuffcloud/issues/35), `docs/api/permissions.md`,
  `docs/api/problems.md#step-up-required`.
- RFC 4226 (HOTP), RFC 6238 (TOTP), the Key URI Format of the Google Authenticator project.

## Addendum: rotation on a change of privilege and a persistent count of wrong codes (2026-12-10, #282, #283)

Two gaps of the first version, found in its review, are closed here. Neither changes a decision
above; both fill in what it left open.

### 1. The session is rotated when its privilege changes (#282)

A step-up marks a session as freshly authenticated, the confirmation of an authenticator ends the
other sessions, switching it off does too. A copy of the token of the session that did it (a
stolen cookie that was read before) kept working with the new privilege. Now all three give the
session **new tokens in the transaction that makes the change** (`Rotation`, `rotate_in` in
`crates/db/src/auth.rs`; the session keeps its id, its age and its absolute timeout): the commit
that marks the session, activates the credential or removes it also replaces the hashes of the
session token and the CSRF token, so there is no instant at which the old token has the new
privilege, and if the session is gone meanwhile nothing is changed (`NoSession`, `401`). The new
cookies are set by `crates/app/src/auth.rs` like every other (the cookie gate stays green), the new
CSRF token is in the body (`csrf_token` of `StepUpState`, `TotpConfirmed`, `RotatedSession`; the
`DELETE /api/v1/account/totp` answer is `200` with that body instead of `204`). A client must send
the new CSRF token from then on. The other sessions of the account behave as before: a step-up
leaves them alone, confirming ends them, switching off ends them when the authenticator was
active. Every rotation is the audit row `session.rotated`.

### 2. Wrong second factors in a row are counted for good (#283)

The throttles of A-03 are in memory: a restart forgets them, and a slow guesser stays under them.
For the *second* step this matters, because it is the last line of defence once the password is
known. Each account with a TOTP credential now has a **persistent counter** (`failed_attempts`,
`last_failed_at` on `credentials`, migration `0005`): every wrong code or recovery code, at the
second step of a login or at a step-up, raises it in the transaction that checked it, and only a
**right second factor** (a code or a recovery code) resets it: not a right password, not time, not
a restart. Only somebody who holds the password can raise it (the second step needs a challenge,
a step-up needs the password first), so a stranger cannot lock anyone out.

The rule (`stuffcloud_core::second_factor::standing`):

| Wrong codes in a row | The authenticator app |
|---|---|
| 1 to 5 | checked (the free failures, equal to the five tries of one challenge) |
| 6 | paused 1 minute after the last wrong code, doubling with each further one: 2, 4, 8, ... minutes |
| 15 to 19 | paused 6 hours after the last wrong code (the cap) |
| 20 | **locked**: no code is checked, however much time passes |

A paused or locked app answers `429` with `Retry-After` (the detail says a recovery code still works)
or `403 second-factor-locked`; the code is neither checked nor counted, and the challenge is not
spent. **A recovery code is never held back** and is the way out: it works during a pause and a lock,
and a right one resets the count. Wrong recovery codes are counted too (they raise the count and so
lengthen the pause of the app) but are always checked: they have 80 random bits, so no number of
guesses that any wait could prevent gets near them, and checking them keeps the owner's way back
open. The operator's `2fa-reset` removes the credential and with it the count.

**Why these numbers.** NIST SP 800-63B section 5.2.2 asks for a limit of "no more than 100
consecutive failed authentication attempts" on a single account; the rule stops at 20, a fifth of
it. To get there, an attacker has to wait the schedule out: 9 waits of 1 to 256 minutes (511
minutes) and 5 of 6 hours (1800 minutes), about 38.5 hours for 20 guesses. A six-digit code
checked against three steps (one of drift either way) is a guess with probability 3 in 10^6, so 20
guesses succeed with probability under 6 in 10^5 (0.006 %), and the lock ends it for good. The
five free failures are the ones a person with a clumsy thumb needs; the 1 minute start is
below what a person notices and above what a script wants.

**It is not the lockout the alternatives rejected.** The account itself is not locked: the password
step, the recovery codes and every session keep working. What is locked is the one factor an
attacker is guessing, and only after 20 wrong codes by somebody who knows the password. The price
for the owner is one recovery code; the price for an attacker who holds the password and wants to
lock the owner out of the app is the same, a bounded nuisance next to what the password alone
allows (the sessions of the account stay, the operator can reset). No anonymous denial of service
is possible.

**What is recorded.** Every wrong one is the audit event `login.second_factor_failed` (a login) or
`step_up.second_factor_failed`, **never sampled** (it is "password right, code wrong"), and the one
that locks writes `second_factor.locked` too; the rows hold the internal id only. The metric
`stuffcloud_auth_rejections_total` has the reasons `second_factor_failed` (a wrong one) and
`second_factor_blocked` (a code that was not checked), apart from `login_failed`. When the mailer is
configured, the owner gets a mail (German and English in one message, no link, code or secret) at
the sixth wrong code in a row and at the lock, never more often (a crossing sends one), through the
existing queue; without a mailer, without an address or with a full queue nothing is sent and
nothing else changes. `stuffcloud-app 2fa-status <login>` shows the count and whether the app is
paused or locked.

**Consequences.** A person who mistypes five times and then sixth waits a minute (or uses a
recovery code); a person who is being guessed against is told. The counter makes the second factor
cost one more column write per attempt, inside the transaction that already ran. The locks and
waits of the two paths (login, step-up) are one count, so splitting guesses between them gains
nothing.
