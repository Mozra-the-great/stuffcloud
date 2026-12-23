# ADR 0039: What refused attempts of a session leave behind, and a limit for enrolments

- Status: Partly superseded by [ADR 0041](0041-second-step-with-a-wrong-passkey.md) (decision 2 for the second step of a
  login, decision 3); the rest stays accepted
- Date: 2026-12-23
- Decided in: issues [#375](https://github.com/Mozra-the-great/stuffcloud/issues/375) and
  [#395](https://github.com/Mozra-the-great/stuffcloud/issues/395),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication)
- Supersedes: in part [ADR 0031](0031-passkeys.md), decision 7 (a counter that went back is written to the audit log
  every time) and decision 8 (which refusals of passkeys are audited); in part the addendum for #373 of
  [ADR 0020](0020-second-factor-and-step-up.md) (the start of an enrolment counts only when no key can encrypt
  it, and an account with a healthy key never meets a limit); and the sentence of [ADR 0035](0035-audit-log.md) that
  a counter that goes back is written every time

## Context

Whoever steals a session has to confirm it before the account can be taken over. Wrong codes are in the audit
log since #282; a wrong password or a refused passkey in a step-up was only in the metrics, which do not name
the account. The audit log has no limit but the age of its rows (ADR 0035), so each new kind of row needs one.

Starting an enrolment opens a write transaction, and nothing bounded how often. With a broken key the starts
were counted after the work, so 60 at the same moment all passed.

## Decision

1. **These refusals are rows `access.denied`** with the actor `user:<id>`, once a minute per account and key, with the
   limiter of every other refusal. A row that cannot be written gives its minute back and is a noted gap.

   | Refused | kind | key |
   |---|---|---|
   | step-up with a wrong password | `session` | `step_up:wrong_password` |
   | step-up with a passkey that is refused, unknown or another account's, or for a ceremony that is not its own | `session` | `step_up:passkey_failed` |
   | password change with a wrong current password | `session` | `password:wrong_password` |
   | a new passkey that is refused, or for a ceremony of another session | `passkey` | `add:passkey_failed` |
   | a new passkey that is registered already | `passkey` | `add:passkey_exists` |

   The last one is now counted as `passkey_exists` in the metrics too. Nothing in a row comes from the request:
   no secret, no credential id.
2. **A login gets `login.failed` for the account that is known**, at most once a minute as before: that of the
   passkey when its signature is refused, and as the second step that of the challenge, also when the passkey is
   unknown or somebody else's, because whoever got there has the password. The owner of a foreign passkey gets no
   row: that somebody knows its id says nothing about that account. A passkey alone that nobody has names
   no account and is only counted. The answer is the same 401 in every case, and the row is written after it.
3. **A counter that went back** (`passkey.counter_regressed`) is written once a minute per account. Only one that
   changes between the check and the write is written with that transaction, every time.
4. **No row**: attempts that a throttle holds back (the failures before them have one), the 21st passkey, a wrong first
   code for an app of one's own, a ceremony or session that merely ended before a login. They are mistakes, or
   say nothing about an account.
5. **Starts of an enrolment count per account, before the work**, whatever comes of them: six in a row pass, then
   the next one waits 1 second, then 2, up to 60; after an hour without one the count is forgotten. Held back is
   429, or the 503 the try would get when the key is broken, both with `Retry-After`.
   *Why these numbers:* somebody who scans the wrong code starts two or three times. They are those of the
   codes no key can open, and the longest wait is short because it protects the database, not a secret.
6. **Nobody is locked out by it.** Only a session of the account with a fresh step-up can raise the count, so no
   stranger can. Nothing but the start of an enrolment asks for it: logins, codes, recovery codes, passkeys and
   the confirmation of an app go on. A thief with such a session can make the owner wait up to a minute,
   again and again; "log out everywhere" ends the session and the count.

## What an attacker can and cannot drown

- One account can cause one row a minute for each of the five keys, one for a counter and one for failed logins:
  at most 7 a minute, about 10,000 a day. The throttles of the password and of step-ups leave far less in
  practice; the two of a new passkey need a session, and to start a ceremony a fresh step-up.
- Nothing is pushed out, because only age removes rows. The first refusal of every account and key within a minute
  has its row, whatever others do. Rows can be filtered by actor, action and key.
- *Can be hidden:* the second refusal of the same kind on the same account in the same minute, so a thief
  whose victim mistypes the password in that minute. The metrics count both.
- *Can be suppressed:* with 4,096 accounts and rules refused within a minute, new ones get no row. That takes as many
  accounts, and the log says how many rows are missing (ADR 0005, addendum for #395).

## Consequences

- Positive: an admin can see that a session tries to confirm itself.
- Negative: a person who mistypes the password has a row about it, for the retention of the log.
- Negative: the counters of two passkeys of one account that go back in the same minute leave one row.
- Negative: whoever sets up an authenticator seven times in an hour waits.

## Alternatives considered

- **An action of its own per refusal** (`step_up.failed`): `access.denied` with kind and key is what #371 made for refused
  writes, and one filter finds them all. Rejected.
- **A row for every attempt**: a session could write without end. Rejected.
- **Counting enrolments that run**, with a place given back after a success: a loop of successful starts, each a write and an
  audit row, would stay without a limit. Rejected.
- **The count of step-ups for enrolments**: an owner who starts too often could then not confirm the session.
  Rejected.

## Links

- `crates/app/src/access.rs` (`Attempt`), `crates/app/src/passkey_api.rs`, `crates/app/src/second_factor.rs`,
  `crates/app/src/throttle.rs` (`ENROLMENT_RULE`), tests in `crates/app/tests/integration/passkeys.rs`,
  `second_factor.rs`, `accounts.rs` and `totp_secrets.rs`

## Addendum: how many accounts fill the table (2026-12-23, #414)

"That takes as many accounts" was wrong. The table holds 4,096 pairs of account and rule, and one account can take about
20 of them within a minute, because each refused permission and each kind of attempt is one. So about 200 accounts are
enough. A passkey whose counter goes back takes one more each (ADR 0041), so an account with 20 copied passkeys about 40.
What follows is the same: no row that was written goes away, and the log says how many are missing.
