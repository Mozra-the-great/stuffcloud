# ADR 0020: Second factor: TOTP, recovery codes and step-up re-authentication

- Status: Partly superseded by [ADR 0025](0025-step-up-for-admin-reset-links.md) (decision 10, the
  reset link without step-up), [ADR 0027](0027-throttle-count-of-a-session.md) (decision 9, the
  throttle count of a step-up and of the enrolment confirmation) and
  [ADR 0039](0039-attempts-of-a-session.md) (addendum for #373, the limit on starts of an enrolment);
  the rest stays accepted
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

## Addendum: hardening after the review of #281 and #286 (2026-12-10, #284)

The reviews of the first two versions found nothing exploitable on its own, but several places
where a second mistake would have been enough. This addendum closes them, states a bound more
exactly than the one above, and says what was decided *against*. No decision above changes except
where a point says so (decision 6: how a recovery code is stored).

### 1. Challenges end when the password or the role changes

A sign-in challenge is the proof "the password was right". A code phished together with the
password stayed usable for the 5 minutes of the challenge, also after the owner had changed the
password or reset it. `set_password`, `redeem_password_reset` and `set_role` (only when the role
really changes) now delete the account's open challenges in the transaction that makes the change
(`forget_challenges` in `crates/db/src/second_factor.rs`, the same call that switching the second
factor off already used). The next second step with such a challenge is the one `401`
(`Unknown`): no code is checked, used up or counted.

### 2. A pending enrolment expires and belongs to a session

`POST /account/totp` stored a secret that stayed pending for ever and that any session of the
account could confirm. Now

- it **expires after 15 minutes** (`PENDING_TOTP_TTL_MS`, counted from `credentials.created_at`,
  the first millisecond that is too late is `created_at + 15 minutes`). Longer than a challenge or
  a step-up (a person has to find the phone, install an app and scan a code), short enough that a
  secret nobody confirmed does not linger in a database that holds secrets in plain text. The
  periodic purge deletes expired pending credentials, `GET /account/second-factor` reports one as
  `off` from the moment it ran out, and the answer of `POST /account/totp` carries `expires_at`;
- it is **bound to the session that started it** (`credentials.enrolment_session_id`, migration
  `0006`; session ids are never reused). `confirm` is checked against it: another session of the
  same account, or an enrolment from before the migration (no session on record), answers `409`
  and changes nothing. Starting again from another session moves the binding to it.

Both refusals are `409 conflict` with a detail that says what to do (start again; confirm in the
session that started it). They are refunds in the throttle: nothing was guessed.

### 3. The challenge is not bound to the client (decided against)

The idea: store a hash of the pre-session CSRF cookie of the password step with the challenge and
require the same cookie at the second step. Not implemented, because it is cheap to build but does
not buy what it promises:

- an attacker who relays the login (a phishing proxy) *is* the client of both steps and has a
  cookie jar of its own, so the binding holds exactly where nobody attacks;
- the API is first-class (ADR 0010): a client with a bearer header or without a cookie jar has no
  such cookie. An optional binding is bypassed by leaving the cookie out, a mandatory one breaks
  every non-browser client of the login;
- what a phished challenge is worth is bounded elsewhere: 5 minutes, 5 tries, single use, ended by
  a password change (point 1), and every wrong code is counted for good (addendum above).

### 4. The database files are owner-only

The TOTP secret is stored in plain text until #152 (decision 4), so the file permissions *are* its
protection. SQLite creates the database, `-wal` and `-shm` with 0644 minus the umask, readable by
every user of the host on a bind mount. `Database::open` (so `serve` and the host commands) now, on
Unix:

- creates a missing database file with mode 0600 itself (the `-wal` and `-shm` take the mode of
  the database file), and sets 0600 on an existing one and on its `-wal` and `-shm` when group or
  others can read it (`crates/db/src/files.rs`). The process umask is not touched, because it would
  also change the mode of the files of the sites that the same process writes. (Setting it needs no
  `unsafe`: `rustix::process::umask` is a safe function, so the workspace's ban on `unsafe` is no
  argument either way; the sites are the whole argument);
- `serve` logs a warning per file that is still group or world readable after that (a file of
  another owner, a file system without modes: network or FAT mounts), with its path and mode, so
  the operator learns it at the start and not from a leak.

A second process that reads the database (the `edge` of ADR 0006, which does not exist yet) has
to run as the same user; widening the mode on purpose is the operator's choice and costs the
warning at every start. On other platforms (Windows) nothing is changed or reported: the rights of a file there come from
the ACL of its directory, which the operator sets; `docs/SPEC.md` section 11 says so. This is an
interim measure: the encryption of #152 (decision 4) replaces the reliance on file modes.

### 5. A renamed dependency cannot bypass the crypto gate

`scripts/ci/check_crypto.py` finds `sha1` in manifests by the dependency's key. A dependency
declared as `foo = { package = "sha1" }` has another key. `deny.toml` now bans `sha1` with
`wrappers = ["stuffcloud-core"]` (only a direct dependency of the crate that computes TOTP may use
it, whatever it is called) and the legacy hashes `sha-1`, `sha1_smol`, `md5`, `md-5`, `md4`
outright, so the dependency graph, which knows the real names, checks what the text scan cannot.
A test keeps the two lists in step. `hmac` is *not* banned: HMAC is no weak primitive and the
gate does not restrict it, so a ban would only get in the way of a later key derivation or token
format.

### 6. What the bound of the lock really is

> **Corrected by #289 (addendum below).** This section took an owner who logs in once a day for
> the worst case. That is wrong: every *right* second factor of the owner restarts the count in a
> row, so **more** logins give a guesser more guesses, not fewer (3 logins a day about 40
> guesses a day, hourly logins 11 an hour). The 1.8 % a year below holds for exactly one login a
> day. The bound that holds for every rhythm is the rolling cap of #289 (10 a day, 1.1 % a year).

The addendum of #283 says 20 guesses succeed with probability under 6 in 10^5. That is the
probability **per cycle**, and a cycle ends with every *right* second factor of the owner:
NIST SP 800-63B counts *consecutive* failed attempts (rev. 3 section 5.2.2, rev. 4 section 3.2.2),
and so do we, so the owner's own login restarts the count. For an attacker who knows the password
and waits out the schedule between two of the owner's logins, an owner who logs in once a day
lets the schedule through with 17 guesses in 24 hours (6 at once, the sixth being the
one that starts the pause, then waits of 1, 2, 4, 8, 16, 32, 64, 128 and 256 minutes and of 6
hours: the 18th guess comes after 26.5 hours). At 3 in 10^6
per guess (three steps are valid) that is 5.1 in 10^5 a day and about **1.8 % a year**, for an
attacker who keeps the password and the schedule up for a whole year *and* is never noticed: the
owner gets a mail at the 6th wrong code of every cycle (when a mailer is set up), every wrong code
is an unsampled audit event, and `GET /account/second-factor` now shows `failed_attempts` and
`last_failed_at` (point 7); a password change ends the whole scenario. The recovery codes are no
way around the bound for the attacker: they have 80 bits and every wrong one is counted too.

**Not implemented (decided again in #289): a slowly decaying long-term counter** that a right
second factor does not reset (for example one failure forgiven per week). It would cut the yearly
figure, but

- it adds a second persistent state, a second rule and a second place where an owner locks
  themselves out: a person with a clumsy thumb and a daily login would reach it by accident, and
  the cost of a false lock (a recovery code, or the operator) is larger than the 1.8 % it removes
  for an attacker who has to be undetected for a year;
- the signal that is missing in that scenario is not a counter but the *notice*, and that exists
  (the mail per cycle, the audit events, the state endpoint). An operator who wants more watches
  `stuffcloud_auth_rejections_total{reason="second_factor_failed"}` and the audit log.

If a deployment needs the bound to hold for years, the fix is the passkey (A-04), not a stricter
counter on a six-digit code.

The mail about wrong codes names the app address as plain text (so a person with several
instances knows which one wrote). A mail client may turn it into a link; it is the operator's own
origin, never a link that does something. "No link" in the text above means: **no action link,
no token, no code and no secret**.

### 7. The state shows the count

`GET /account/second-factor` returns `failed_attempts` (0 without an authenticator) and
`last_failed_at` (only while the count is above 0), so an owner without a mailer sees an attack
when they look, and a client can tell why it gets a `429`. The command `2fa-status` showed both
already; CLI and API stay in step. Because the owner's own right code resets the count, the audit
events remain what shows an attack that was over before the owner looked.

### 8. A code that was not checked costs the address a failure

A second step or step-up with the app paused or locked is not checked, so it is no guess and
the account's count stays; it was *refunded* in the throttle of the client address. With a valid
challenge (or session) in hand, that made an unthrottled loop of `IMMEDIATE` transactions possible
(the answer never wrote anything, but the transaction took the write lock). It now counts as one
failure of the client address, never of the account (`Reservation::blocked`): 21 per address and
then the doubling waits of the address rule (A-03). A person on a paused app waits a minute
anyway; one on a shared address is limited by the same rule as for wrong passwords.

### 9. Recovery codes are stored with a salt of their own

Decision 6 stored a recovery code as an unsalted, domain-separated SHA-256. Now each code gets 16
fresh random bytes from the operating system (`recovery_entry`, `crates/db/src/second_factor.rs`;
the `app` crate draws them) and is stored as `SHA-256(domain, salt, code)` next to its salt
(`recovery_codes.salt`, migration `0006`). A request checks the account's unused rows (at most
ten), each with its own salt, in constant time per comparison, and uses up the row with one
`UPDATE` that matches an unused row only.

**Against NIST SP 800-63B (rev. 3 section 5.1.2.2).** For a look-up secret below 112 bits of
entropy the standard asks for a salt of at least 32 bits, unique per secret, and a suitable key
derivation function with a cost factor. This meets the salt (128 bits, per code) and the approved
hash. It does **not** add a cost factor, deliberately:

- the cost factor exists to make guessing a low-entropy secret expensive. 80 random bits are not
  guessable: with the salt every code is a search of 2^80 hashes of its own, no table is shared
  between codes or accounts, and an iteration count of 10^4 to 10^5 would add 13 to 17 bits to
  that, which does not change what an attacker can do;
- whoever can read the database to attack the hashes offline reads the TOTP secrets in plain text
  next to them (decision 4) and needs no recovery code: the hash protects nothing the file does
  not already give away. When #152 encrypts the secrets, the recovery codes are the weakest row
  left, and stretching them (PBKDF2 or Argon2id) becomes the thing to decide in that change;
- a cost factor is paid on the one request of a person without a phone (ten rows, each hashed).

**Migration `0006`.** The rows that exist keep their unsalted hash and `salt` NULL, and keep
working: the server never knows a code, so it cannot rehash them, and invalidating them would lock
out an owner who lost the phone on the day of the upgrade. They are checked as the unsalted hash
they were, until they are used up or the owner asks for a new set
(`POST /account/recovery-codes` replaces all rows, old and new); only the salted form is written
from now on. A pending enrolment that exists at the migration has no session on record and
expires after 15 minutes: the person starts it again.

### 10. The migrations are tested on an existing database

`migrations_five_and_six_keep_the_rows_of_an_existing_database` (`second_factor_tests.rs`) builds
a database at schema version 4 with a password, an active and a pending TOTP credential,
unsalted recovery codes, a session and an open challenge, runs `0005` and then `0006`, and
checks the rows, the defaults, the checksums, that the old codes still work once and that a new
set replaces them. That the table refuses a salt of the wrong length is a test of its own,
`a_salt_of_the_wrong_length_is_refused_by_the_table`.

### What a reviewer should verify

- Points 1, 2 and 8 are in `crates/db/src/second_factor.rs`, `accounts.rs`, `auth.rs`
  (`forget_challenges`, `confirm_totp`, `purge_pending_totp`) and `crates/app/src/throttle.rs`
  (`Reservation::blocked`); every boundary has a test on both sides.
- Point 4: the files are 0600 after `Database::open` on Unix, and the warning names a file only
  when its mode could not be changed.
- Point 9: the one `Sha256::new()` of the recovery code (`recovery_digest`) is the gate's reviewed
  call site; the legacy form is the same function with an empty salt.

## Addendum: a rolling cap on wrong codes, and the leftovers of the review of #288 (2026-12-10, #289)

The verification review of #288 found nothing exploitable, but one justification too optimistic
(section 6 above) and a few nits. This addendum states the real bound, adds the cap that makes it
hold for every rhythm, re-decides the decaying counter, and closes the nits. No decision above
changes except what the corrected section 6 says.

### 1. The bound of the count in a row, as a function of the owner's rhythm

A right second factor of the owner resets the count in a row (NIST counts *consecutive* failures,
and a reset by the owner is what keeps the owner from locking themselves out). The guesser who
holds the password waits out the schedule between two right codes, so the guesses it gets per
cycle depend on the time `T` between them: 6 at once (the five free ones and the sixth, which
starts the first pause) plus one for every pause of the schedule that fits into `T`. The pauses
are 1, 2, 4, ..., 256 minutes (511 minutes together) and then 6 hours each, up to the 20th wrong
code, which locks the app until a recovery code is used: so at most 20 per cycle, whatever `T`.

| The owner's right second factor | Guesses per cycle | Per day | Per year | Chance in a year (3 in 10^6 each) |
|---|---|---|---|---|
| every hour | 11 | 264 | 96 360 | 25 % |
| every 8 hours (3 a day) | 14 | 42 | 15 330 | 4.5 % |
| every 12 hours | 15 | 30 | 10 950 | 3.2 % |
| once a day | 17 | 17 | 6 205 | 1.8 % |
| every 2 days | 20 (locked) | 10 | 3 650 | 1.1 % |
| every week | 20 (locked) | 2.9 | 1 040 | 0.3 % |

These are the figures of an attacker who keeps the password *and* the schedule up for the whole
year without the owner noticing (the mail at the 6th wrong code of every cycle, the unsampled audit
events and the state endpoint are what should end it, and a password change ends the scenario for
good). The more often the owner logs in, the worse it gets: the count in a row is a bound for an
owner who is rarely there and none for an owner who is often there.

### 2. The rolling cap: at most 10 wrong codes of the authenticator app in any 24 hours

Every wrong *code* of the app (not a recovery code) that was checked is written to
`second_factor_failures` (migration `0007`: the credential and the moment). Once ten of them are
younger than 24 hours, **no code is checked** until the oldest of those is a day old:

- `stuffcloud_core::second_factor::in_window` is the one rule (pure; unit tests on both sides of
  the cap and of the millisecond a row leaves the window, a property test against a naive count,
  and a regression test that simulates the rhythms of the table above). A wrong code counts from
  the millisecond it was given until `at + 24 h - 1 ms` and is forgotten at `at + 24 h`. A time
  after `now` (a clock that went back) counts too.
- **A right second factor clears nothing of it, a restart forgets nothing.** A password change or
  reset does not clear it either: a reset needs only the mailbox, so clearing it there would hand
  the budget back to anybody who has the password and the mailbox. Only time, or the removal of the
  credential (switching it off, the operator's `2fa-reset`, deleting the account: `ON DELETE
  CASCADE`), empties it.
- The answer is the existing `429 too-many-requests` with `Retry-After` (up to 86 400 seconds) and
  the detail "too many wrong codes in the last 24 hours, so the authenticator app is paused (a
  recovery code still works)"; no new problem type. A code that was not checked is the existing
  metric `second_factor_blocked` and costs the client address one failure, exactly as a pause does
  (`Reservation::blocked`). Each wrong code is the existing unsampled audit event; there is no new
  event and no new mail (the mail goes out at the 6th wrong code of every cycle and at the lock).
  The state endpoint is unchanged (section 4); `stuffcloud-app 2fa-status` shows the window ("wrong
  codes of the authenticator app in the last 24 hours: n of 10") once it holds a wrong code.
- **Which answer wins** when several apply: locked (`403`, a recovery code is the way out), then
  the cap, then the pause. The cap is read in the transaction that checks the code, like the
  count in a row, so parallel requests cannot pass it.
- **Recovery codes keep the rule of #283**: never held back, wrong ones counted in a row but not
  in the window. They have 80 random bits, so no number of guesses that any wait could prevent gets
  near them. Writing them to the window would also let a guesser keep the cap shut for ever with
  wrong recovery codes (they are always checked, so it would never free); as it is, shutting it
  costs ten real wrong codes a day, which is the number the cap allows anyway.
- **Storage.** A credential never holds more than ten rows: a row is written only for a code that
  was checked, a code is checked only while fewer than ten rows are younger than a day, and every
  write deletes the rows that are a day old first. The periodic purge deletes the old rows of
  credentials nobody guesses at any more. Migration `0007` only adds the table and its index; the
  test `migration_seven_adds_the_window_to_an_existing_database` runs it on a database at version
  6 with an active credential and checks the counters, the checksum, that the old credential writes
  its first row and that deleting the credential removes it.

**Why 10.** The cap is the only bound that does not depend on the owner's rhythm: at most 10
guesses a day, about 3 650 a year, a chance of **1.1 % a year** for the attacker of section 1 who is
never noticed, whatever the owner does. Two things limit the number from below: it has to be more
than the free failures of one cycle (5, the tries of one challenge), so that a person with a clumsy
thumb who logs in once never meets it, and an owner gives 0 to 3 wrong codes on a bad day. Above
that it should be as small as it can be, because the budget is what the table of section 1 shows.
10 is two full challenges of typos. The 20 of the issue (2.2 % a year) was rejected: it would bind
only the rhythms of 12 hours and faster, and leave the daily and the two-day owner at 17 and 10
a day, so a cap of 20 would not even have improved on the corrected figure of section 6 for the
most common rhythm. The cap is one constant (`CAP_WRONG_CODES`) next to the window
(`CAP_WINDOW_MS`).

**What it costs the owner.** A person who gave ten wrong codes in a day (a phone whose clock is a
minute off does that: every code is wrong) uses a recovery code until the oldest of them is a day
old. A guesser who holds the password can fill the window on purpose, once a day, and keep the app
paused for the owner for as long as it likes; the owner sees it (the mail, the audit events, the
state endpoint, `2fa-status`) and has a way out that costs one recovery code: log in with it (the
login is fresh for 5 minutes), change the password (which ends every challenge of the guesser) and,
if wanted, ask for a new set of recovery codes. The guesser has gained nothing; the owner has lost a
day of convenience and one code. No anonymous denial of service is possible: the second step needs
a challenge, which needs the password.

### 3. The decaying long-term counter, decided again

Section 6 above declined "a slowly decaying counter that a right second factor does not reset"
because it adds a second persistent state, a second rule and a second place where an owner can lock
themselves out, for a figure (1.8 %) that was too optimistic. With the figures of section 1 the
decision is reversed in the one place that matters and kept where it does not:

- what #289 adds *is* such a counter, but a **window instead of a decay**: it forgives everything
  at once after a day instead of one failure a week, so it has no state to reason about except
  "how many in the last 24 hours", an absolute bound per day instead of a trend per year, and an
  owner who locks themselves out is free within a day (a counter that decays one failure a week
  would hold a person for weeks);
- what stays declined is a **long memory**: anything that remembers a wrong code for weeks locks a
  careful owner out by accident, and the cost of a false lock (a recovery code, or the operator) is
  larger than what a longer memory saves against an attacker who has to stay undetected for a year.
  The remaining 1.1 % a year are the price of keeping the owner out of that trap; the answer to more
  is the passkey (A-04), not a stricter counter on six digits;
- the count in a row and its lock at 20 stay: the cap bounds *how many*, the count in a row bounds
  *how fast* and ends in a lock for the guesser who does not stop.

### 4. Hardening nits

- `crates/db/src/files.rs` pointed to a `docs/OPERATIONS.md` that does not exist; it points to
  `docs/SPEC.md` section 11.
- `redeem_recovery` ignored the row count of its `UPDATE ... WHERE used_at IS NULL`. The immediate
  transaction already makes it exactly one, so this is defence in depth: any other count is "not
  accepted" (`None`, a wrong code like any other). The test
  `a_recovery_code_whose_row_cannot_be_used_up_is_not_accepted` makes the statement change no row
  with a trigger that skips the update.
- Section 4 of the #284 addendum no longer gives "no `unsafe`" as a reason against a process umask
  (`rustix::process::umask` is safe); the reason that stays is the files of the sites. Section 10
  now says that the salt-length test is `a_salt_of_the_wrong_length_is_refused_by_the_table`.
- **The state endpoint and a read token** (decided, not changed): `GET /account/second-factor`
  needs `account:read`, which an API token of the owner can have, and shows `failed_attempts` and
  `last_failed_at`. A guesser who holds the password *and* has stolen such a token can see when the
  count in a row falls to 0 (the owner logged in) and time a new cycle after it: a reset oracle.
  It needs a second, separate theft, and it is worth less than it was: the rolling cap bounds the
  guesses of every cycle to 10 a day, and the window itself is not in the endpoint. Hiding the
  count from tokens would take the signal away from the owner's own scripts, which is what it is
  for.

### 5. The crypto gate sees `ring`

`ring` (in the tree through rustls) names SHA-1 `SHA1_FOR_LEGACY_USE_ONLY` and
`HMAC_SHA1_FOR_LEGACY_USE_ONLY`; neither the `sha1` pattern of `check_crypto.py` nor the `deny.toml`
bans matched them (the bans name the SHA-1 crates, and ring is not one). The `sha1` pattern now
also matches every `*SHA1_FOR_LEGACY_USE_ONLY` (ring's digest, HMAC, HKDF and signature modules)
and `PBKDF2_HMAC_SHA1`, in code only: a use outside the one reviewed call site of the TOTP code is
a finding, and so is one more at that site. The gate's tests have a fixture for each form, lookalikes
that must not match, and a test that the count of the reviewed site catches a ring constant.

### What a reviewer should verify

- `in_window` and its boundary (`at > now - 24 h`), the order locked, capped, paused (`blocked_totp`),
  and that only a wrong *code* writes a row (`consume_factor`): `crates/core/src/second_factor.rs`
  and `crates/db/src/second_factor.rs`.
- Migration `0007`: the rows go with the credential and hold no code, secret or address.
- The numbers of sections 1 and 2 (the schedule, 3 in 10^6 per guess, 365 days).

## Addendum: one transaction, the count in the answers, and smaller findings (2026-12-22, #305)

The security review of the second factor found six points. The first, the throttle count of a
step-up, changes decision 9 and is [ADR 0027](0027-throttle-count-of-a-session.md). The others fill
gaps and are recorded here.

- **The code and the session are one transaction.** The second step of a login committed the use of
  the code first and created the session afterwards. An error in between answered 500, spent the
  code (a recovery code for good) and counted as a wrong attempt. `Database::complete_second_step`
  now checks the factor, uses it up, ends the challenge and stores the session in one immediate
  transaction. The step-up already was one transaction.
- **What can fail is done first.** The names of the account, the new tokens, the recovery codes as
  the answer shows them and every timestamp are made before the commit. An error of the server on
  the way (database, random source) refunds the attempt in the throttles, because it says nothing
  about the code. A refusal of the code is still a failure.
- **The password check of #307 is part of it.** The second step compared the stored hash with the one
  it had read before the code check. Every change and reset of the password ends the open
  challenges in its own transaction (addendum #284), so a challenge that is still there inside the
  second step's transaction proves the password it was opened for. The separate comparison and its
  function are gone; its test runs against the new transaction. It also refused a login by
  mistake when a parallel login stored the same password under new hashing parameters.
- **The answers say how many recovery codes are left** (decision 6): `recovery_codes_remaining` in
  the answer of the second login step and of a step-up, only when a recovery code was used. The
  command line has no command for either step; `2fa-status` shows the number.
- **A clock that was set back.** The end of the step-up window counted from the later of login and
  step-up. With the clock behind the login a step-up counted for nothing, and the route
  answered 500 after the rotation. The step-up mark alone decides once there is one. A login in the
  future still proves nothing.
- **No secret in `Debug`.** The requests and answers that carry a secret, a code, a challenge or a
  CSRF token print their other fields only, with a test for each type.
- **One answer for a session that ended meanwhile**: 401 "the session has ended" from the step-up too.

## Addendum: the later wait, proofs and pauses from the future (2026-12-23, #291, #331)

- **Cap and pause: the wait that ends later is the answer** (refines the order of the #289 addendum:
  locked, capped, paused). With 11 wrong codes in a row the pause can be 32 minutes while the
  tenth-newest wrong code is a day old in one; the answer promised a check after a minute and the retry
  ran into the pause. The lock still comes first, and an equal wait is reported as the cap.
- **A reused right code counts as a wrong one**, in a row and in the rolling window. A code whose time
  step was used already (a double click, a replay by somebody who saw it) is refused like any
  wrong code and writes the same row. It is the conservative side: the server cannot tell the two
  apart, and an exemption would tell a guesser that the code had been right.
- **A proof from the future is withdrawn.** The #305 addendum says that a login in the future proves
  nothing. It did again when its time came: a session begun while the clock ran ahead became fresh
  for five minutes on that day, for whoever held it. A lookup that finds the deciding time (the
  step-up, or the login when there is none) after now replaces it by a mark that never counts
  (`NO_PROOF`), and the person steps up again. There is no tolerance: a clock that was corrected by a
  second costs one step-up. *Limit:* only a lookup can see it. A session that nobody uses between the
  correction and the time of its login is fresh then, for five minutes. Accepted: "log out everywhere"
  ends it, and any request made with it before withdraws the proof.
- **A wait is never longer than its rule**, also when the last failure lies in the future: it counts as
  one of now, in memory and in the database, so the wait runs down from the next attempt. Before, a
  clock that had run a year ahead kept an account or an app waiting for a year. The rows of the
  rolling window keep their times: at most ten wrong codes made under a wrong clock hold the app back
  until those times are a day old, and a recovery code or `2fa-reset` works.
- **What "costs nothing" means** (corrects the #305 addendum in two details). An attempt that ends in an
  error *answer* of the server costs neither the code nor a try. A client that hangs up or runs into
  the time limit while the transaction is written gets no answer: the transaction may still commit,
  so the code can be used up and the session started or rotated, and the attempt counts as a failure
  in the throttles. And not every timestamp is made before the commit: the times of the new session
  in the answer of a login are formatted after it. They come from the clock and the configured
  timeouts, so it fails only for a clock beyond the year 9999.

The tests: `crates/core/src/second_factor.rs` and `throttle.rs`, `crates/db/src/second_factor_tests.rs`
and `auth_tests.rs`, `crates/app/src/throttle_tests.rs`, `crates/app/tests/integration/second_factor.rs`.

## Addendum: the cap of a day and a clock that was set back (2026-12-23, #342)

**Replaces**, in the addendum of the same day, that the rows of the rolling window keep their times: ten
wrong codes booked while the clock ran a year ahead would have held the app back for a year, although no
wait should be longer than its rule. A wrong code in the future now counts like one at the present
moment, and the first attempt after the correction writes that down, so the cap ends a day later at the
latest. All ten still count: a clock that goes back gives no budget back.

## Addendum: encrypted TOTP secrets (2026-12-23, #350)

*Since #366* the plain text is padded and the format tag of the associated data is another one; the rest
stands (ADR 0010, addendum "a stored secret is bound to its server").

Decision 4 kept the secrets as base32 text until #152 brought a key that lives apart from the
database. It has, so this completes the decision.

**Format.** With a usable key, `credentials.data` is `sealed1:<key id>:<nonce>:<ciphertext>`
(base64), made by the cipher of the write-only secrets (XChaCha20-Poly1305, ADR 0010 addendum) with a
fresh random nonce per write. No base32 text has a `:`, so the prefix decides. The associated data
names the account and the credential (`credential`, `<user id>/<credential id>`, `totp`): a text copied
to another account or credential does not open. (SQLite can give the id of a deleted credential to the
next one, so an old text of the *same* account may open again for whoever can write the database.) The row is
inserted empty and filled in the same transaction, because its id is part of the associated data; the
plain text is never written. `db` gets the keys as a trait (`SecretCipher`), `app` implements it: the
key, the nonce and the call of the cipher stay where they were.

**Without a key: plain text as before, with a warning.** Refusing the enrolment would leave every
account of such an instance with a password alone, which is worse than a second factor whose secret
sits next to the password hashes. The app warns at every start, and `secrets status` counts the
secrets in plain text. **A key that is configured but not valid is different**: the operator
asked for encryption, so a new enrolment is refused (503) rather than stored in plain text. When the
key was removed on purpose, new enrolments are plain text again and the start says both.

**Key lost or wrong.** A code is not judged: `503 second-factor-unavailable` from the second login
step, a step-up and the confirmation of an enrolment. Nothing is counted: not in a row, not in the
24 hours, not against the challenge, the account or the address. (A paused or locked app costs the
address a failure; here everybody behind an address meets the fault at once, and their recovery codes
have to get through.) The pause and the lock are checked first and keep their answers. Only a holder
of the password or of a session can see the 503; for a stranger nothing changes. Recovery codes,
switching the factor off and `2fa-reset` need no key. The log has the reason, the answer does not.

**Rows that exist.** A start with a key encrypts the plain ones; `secrets rewrap` takes those and the
ones under an older key. Both go in batches of 100, one transaction each that holds the write lock from
its first read, and change `data` only: the replay guard `last_step` and the counts stay, and an
enrolment, a confirmation or a login at the same time sees the old text or the new one. A crash leaves
rows of both kinds, all readable; the next run does the rest. The start leaves older keys alone, so
that a rotation stays a deliberate step. The counts per key in `secrets status` include these secrets:
an old key can go when its count is 0.

**The old plain text in the file.** Replacing a row leaves its text in free pages and in the
write-ahead log. Three measures: every connection sets `secure_delete`, which overwrites what is deleted
from now on; after the rows are encrypted, `VACUUM` rebuilds the file and a truncating checkpoint empties
the log; and the table `plain_text_traces` (migration `0012`) counts the secrets written as plain text
and up to which one the file was cleaned, so a crash, a full disk or another reader only postpones it to
the next start or rewrap. The answer of `rewrap` and the status say whether some may be left. The copy is
built in memory, because the container has no writable place for temporary files (since #438 in a file next to the
database, [ADR 0045](0045-export-and-deletion-of-an-account.md), addendum). *Limits:* old backups
and snapshots keep the plain text, and so may the blocks of an SSD or a copy-on-write file system.

**Recovery codes are not stretched** (the question that #284, section 9, left to this change). They
are 80 random bits with a salt each; the argument of that section never depended on the plain text next
to them, and 2^80 hashes per code are out of reach without a cost factor too.

**In memory** the secret, its text and the row are zeroised on drop; the padded key inside the HMAC of a
check is not. The answer of an enrolment carries the secret to the person who asked, so the buffers of
the serialiser and the HTTP server hold it for a moment.

**What a thief gets.** A copy of the database or a backup alone: no TOTP secret. The database and the
key file: all of them, as before. Whoever can *write* the database can delete a credential, or put
an older ciphertext of the same credential back.

The tests: `crates/core/src/keyring.rs`, `crates/db/src/totp_secrets_tests.rs`,
`crates/app/src/secrets_tests.rs` and `cli_secrets_tests.rs`,
`crates/app/tests/integration/totp_secrets.rs` and `process.rs`.

## Addendum: passkeys as a factor and as a step-up (2026-12-23, A-04, #34)

Closes the open point on passkeys ([ADR 0031](0031-passkeys.md)). What changes here:

- **The second step is on when the account has an active authenticator app or a passkey.** The
  `methods` of the 202 answer name what works now: `totp`, `passkey` (only one of the current app
  address), and always `recovery_code`.
- **Recovery codes belong to the second factor, not to the app**: the first factor of either kind
  brings them, they stay while one is left, and go with the last one.
- **A passkey alone is a step-up** (`POST /api/v1/auth/step-up/passkey`), because it always proves the
  person as well as the device. It rotates the tokens of the session like the password does.
- **A right passkey ends the row of wrong codes** like a right code. The rolling cap keeps its rows.
- **`2fa-reset` removes the passkeys too** and `2fa-status` shows how many there are.

## Addendum: attempts without a usable key, and plain rows next to one (2026-12-23, #373)

**A limit for what no key can judge.** `503 second-factor-unavailable` costs neither the account nor the address
anything, so whoever had the password could open write transactions, and write error lines, without end.
Now the server counts these answers per account, in memory:
- 5 are free; from the 6th in a row on the next ones wait 1 second, then 2, up to 60; after an hour without
  one the count is forgotten. An attempt during the wait gets the same 503, with `Retry-After`, before any
  write transaction. *Why these numbers:* a person tries a code two or three times, and 5 are as many as a
  challenge takes. The longest wait is short, because holding back protects only the database, not a secret.
- Codes (login, step-up, confirmation) and the start of an enrolment count apart, because a new app can be
  set up under a new key while the old one does not open. A new secret that is stored clears the count of
  the codes.
- **Nobody is locked out.** What is held back would have been refused anyway. Recovery codes and passkeys
  (login, second step, step-up) are never asked about, the address is not part of the key, and the
  password throttles stay untouched. A stranger never reaches it: the password or a session comes first. A
  repaired key needs a restart, which empties the count.
- Attempts that run at the same time are not counted before they end, so a healthy account never meets this
  limit. How many codes run at once is bounded by the throttles of the account. Starts of an enrolment were not
  bounded by anything; they have a limit of their own since [ADR 0039](0039-attempts-of-a-session.md).
- The line in the log comes at most once a minute, with the number of those held back.

**Plain rows while a key is configured.** They open, and the next start encrypts them. Whoever can write the
database can thus replace the secret of an account with one of their own.
- *Refusing plain rows once none are left* was weighed and **rejected**. The same person can put a
  password hash of their own into the row of the user, or delete the credential, and needs no plain row.
  The refusal would live in the memory of one process, or in the same database. And it would lock out the
  people of a table that was restored from an old backup.
- *A warning* is what is **decided**. `plain_text_traces` counts what the app itself wrote in plain text and up to
  where the file was cleaned. When all of that is gone and a plain row is there, something else wrote it: the
  start and `secrets rewrap` say so, with the number and the internal ids of up to ten accounts, before they
  encrypt it. The command then ends with an error, once.
- *Limits:* somebody who knows this table can raise its count too, and nothing is said while a clean-up of the
  file is still to do. It finds mistakes and careless attackers.

**A key that is lost for good: the new key comes first.** With the variable set and the file gone, setting up an
authenticator is refused, so whoever removed the old one first had none. The README says it in this order: a new
key with a new name, a restart, then recovery code, removal, new set-up.

The tests: `crates/app/src/throttle_tests.rs`, `secrets_tests.rs` and `cli_secrets_tests.rs`,
`crates/db/src/totp_secrets_tests.rs`, `crates/app/tests/integration/totp_secrets.rs`.

## Addendum: the number of a credential can come again (2026-12-23, #395)

The addendum for #350 says that SQLite can give the id of a deleted credential to the next one. It did not say
what follows: when the *newest* credential of the table is removed and the same account sets up an
authenticator before anybody else does, the new one has the same id and thus the same associated data. A
ciphertext from before the removal opens in its place, and no warning about plain text comes, because it is
none. Whoever can write the database and has kept the old text (from a backup) and the old app has a second
factor of the account again, also when it was removed because the phone was stolen.

It stays so. The same person can write a password hash and delete the credential instead, and needs neither
the old text nor the old app. Ids that never return would need the table rebuilt with `AUTOINCREMENT`, or a
new form of the associated data for every stored secret. A new key with a new name, a rewrap and the removal of the old key from the key file make
every old text useless. The test is `an_old_text_opens_again_when_the_number_of_its_credential_does`.

## Addendum: the reason for plain hashes of recovery codes, set-ups from the future, two events (2026-12-25, #43)

- **Section 9 of #284, the second reason is out of date.** It said that whoever reads the database finds the TOTP secrets in plain text next to
  the recovery codes. Since #350 they are encrypted when a secrets key is set, so with one the hash does protect something. The
  first reason carries the decision alone, as the addendum for #350 says: a code is 80 random bits with a salt of its own, and 2^80
  hashes for each code are out of reach. The format stays. ASVS 5.0.0 (6.5.2) asks for a password hash below 112 bits; this is an
  accepted deviation, listed in [auth.md](../security/auth.md).
- **A set-up from the future is over** (completes section 2 of #284). An authenticator app that was started more than 60 seconds ahead of the clock can
  no longer be confirmed and is purged; before, it waited for as long as the clock had been wrong. The same holds for the challenge of a login. The rule
  and its reasons are in [ADR 0005](0005-auth-model.md), addendum of the same day.
- **`totp.confirmation_failed`**: a wrong code at the set-up has a row in the audit log, at most one a minute per account. It counted in the
  metric and the throttle only.
- **`login.second_step_started`**: see the addendum of ADR 0005.
