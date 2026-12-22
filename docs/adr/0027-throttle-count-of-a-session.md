# ADR 0027: Attempts from a session have a throttle count of their own

- Status: Accepted
- Date: 2026-12-22
- Decided in: issue [#305](https://github.com/Mozra-the-great/stuffcloud/issues/305) (security
  review of the second factor), [SPEC 6](../SPEC.md#6-users-roles-and-authentication)
- Supersedes: the last sentence of decision 9 of [ADR 0020](0020-second-factor-and-step-up.md)
  ("Enrolment confirmation and step-up use the same reservation"), and for the password change the
  account count of the local accounts addendum of [ADR 0005](0005-auth-model.md). The numbers of the
  rules, the address rule and everything about logins stay.

## Context

A step-up, the confirmation of an authenticator and a password change check a password or a code
for somebody who already has a session. They were reserved on the account's id, the count that
failed logins raise. Anybody who knows a login name can raise it, from many addresses, and keep it
at its longest wait of 15 minutes. The owner, logged in, then got 429 for each step-up and so could
not change the password, manage the second factor or do anything else behind a step-up, just
when the account was under attack. The known-address exemption was switched off for the step-up
and the confirmation, so it did not help.

The limit has a purpose too: whoever stole a session must not guess the password with it.

## Decision

1. **A count per account for attempts from its sessions** (`AccountKey::InSession`), with the numbers
   of the account rule: 10 free failures, then waits doubling to 15 minutes, forgotten after an
   hour. `Throttles::reserve_in_session` checks this count and the client address. The three routes
   share it. Only a holder of a session can raise it.
2. **A failure counts on the account's id as well**, but that count is not asked. Guesses made
   with a session slow down logins as before, so a thief has no second, separate budget on top of
   the login's. A success clears both, as a success did before.
3. **No address is exempt.** A thief may share the owner's address (a malicious program on the
   same machine, the same network), and a success makes no address known.
4. **The persistent limits of the second factor stay as they are.** The count of wrong codes in a
   row, the pause, the lock and the rolling cap of 10 wrong codes in 24 hours live in the database
   and hold for logins and step-ups together.

## Consequences

- Positive: failed logins of strangers no longer reach a person who is logged in.
- Positive: a stolen session gets 11 checks and then one per wait, from any number of addresses.
- Negative: a thief who fails step-ups on purpose can hold back the owner's step-up. They need a
  session for that, and the owner can end it with "log out everywhere", which needs no step-up.
- Negative: the address rule still applies. Strangers behind the owner's own address can hold back
  the owner for its waits (the accepted residual risk of ADR 0005).
- The wrong codes of a guesser who knows the password still pause the authenticator app for
  everybody (ADR 0020 addendum); a recovery code works then, in a step-up too.

## Alternatives considered

- **The known-address exemption, as the password change had it**: it misses a new address, every
  restart (the table is in memory), an account that only registered, and every installation behind
  an unlisted proxy. It also exempts a thief at the owner's address.
- **A count per session**: a thief who can start sessions, or holds several, gets a budget for each.
- **No account count for sessions, the address rule only**: password guesses without a limit from
  many addresses.

## Links

- `crates/app/src/throttle.rs` (`reserve_in_session`), used in `crates/app/src/second_factor.rs` and
  `crates/app/src/accounts.rs`
- Tests: `crates/app/src/throttle_tests.rs` and `crates/app/tests/integration/second_factor.rs`, both
  directions
