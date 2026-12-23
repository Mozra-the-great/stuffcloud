# ADR 0041: A wrong passkey after the right password is always in the audit log, and counts against the password step

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#414](https://github.com/Mozra-the-great/stuffcloud/issues/414), found by the security verification
  of [#405](https://github.com/Mozra-the-great/stuffcloud/pull/405)
- Supersedes: in part [ADR 0039](0039-attempts-of-a-session.md), decision 2 (a refused passkey as the second step is a
  `login.failed`) and decision 3 (one row a minute per account for a counter that went back). Completes
  [ADR 0031](0031-passkeys.md), decision 8 (what a refused passkey counts against)

## Context

A refused passkey after the right password was a `login.failed`, at most once a minute per account, with the same limit as a
wrong password. Anybody can cause a wrong password: one a minute was enough to hide that somebody had the right one. For
a wrong code this is an event of its own that is never held back (ADR 0020).

A row that is never held back needs another bound. A wrong code has one: the fifth ends the password step. A refused
passkey counted against nothing but the client address.

## Decision

1. **A row of its own**: `login.second_factor_passkey_failed`, with the account as actor and key, for every passkey that is
   refused as the second step while the password step is open: a wrong signature, an unknown passkey, somebody else's, and
   one whose counter went back, also when it went back between the check and the write (it has its
   `passkey.counter_regressed` too). No limit holds it back. It is not the
   action of a wrong code, so an admin sees which of the two it was.
2. **It counts against the password step**, together with wrong codes: the fifth ends it. The row and the count are one
   transaction, so there is none without the other; an error of the database is a 500 and counts nothing.
3. **When the password step is over** (used, expired, ended by the fifth, by a change of the password or the role, or because a
   passkey of the account was removed meanwhile), an answer to
   options that were fetched before is a `login.failed` as before, at most once a minute.
4. **A counter that went back** is written once a minute **per passkey**, so a second copied passkey is not hidden by the
   first.

The answer is the same 401 in every case. A login with a passkey alone stays as ADR 0039 says.

## What it means

- Nobody is locked out: only somebody with the right password can end a password step, it is the step they started, and
  the next one is a login away. A refused passkey still does not count for the account or pause the authenticator app.
- An attacker with the password can write at most five rows for each time they log in with it, and the client address is
  slowed down after 20 failures. That is the bound of a wrong recovery code too.
- A person who takes the wrong key five times types the password again.

## Alternatives considered

- **The action of a wrong code** (`login.second_factor_failed`): one filter for both, but the log would not tell a guessed
  code from a foreign passkey. Rejected.
- **A limit of its own, once a minute**: whoever has the password would hide the second try behind the first. Rejected.
- **No count**: rows without an end for one login. Rejected.

## Links

- `crates/db/src/second_factor.rs` (`refuse_second_passkey`), `crates/app/src/passkey_api.rs`,
  `crates/app/src/access.rs` (`audit_counter`), `crates/app/tests/integration/passkeys.rs`
