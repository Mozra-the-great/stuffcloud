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

## Addendum: two budgets, and the end of all sessions (2026-12-23, #331)

- **Corrects decision 2**, which says that a thief has no second budget on top of the login's. That is
  true in one direction. A failure from a session counts on both sides, so after 11 of them neither a
  session nor a login is checked. A failed login does not count for the sessions (that is the point
  of this ADR), so 11 wrong logins followed by 11 wrong attempts from a session are all checked: 22 at
  once, and then one per wait on each side. Accepted: the thief needs a session for the second eleven,
  the waits grow on both sides, and counting logins against the sessions would bring back
  the attack this ADR removes. A test pins the 22.
- **The end of every session ends the wait they caused.** The owner could throw the thief out with "log
  out everywhere" (the way out named under Consequences) or a password reset, but the count stayed for
  up to an hour, and the owner's next step-up waited for what the thief had done. Both now forget
  the failures of `AccountKey::InSession` after their commit (`Throttles::forget_sessions`). The count
  of the logins and those of the addresses stay, because guesses at the password remain guesses, and a
  running attempt is still booked when it ends. The end of *one* session forgets nothing: the
  others may be the thief's. It gives a thief no guesses: they lose every session with it and need the
  password for the next.

## Addendum: requests held open across the end of a session (2026-12-23, #342)

- **Corrects the last sentence of the addendum above** ("It gives a thief no guesses"). A step-up or a
  password change is authenticated before its body arrives and looked the session up again only in
  the write after a right password. A thief could hold requests open, let the owner log out everywhere,
  which forgot the count, and then send the bodies: 11 more passwords were checked, 33 at once instead of
  22, and their failures held back the owner's next step-up.
- **The session is looked up again once the attempt has its place** and before any password is checked
  (`AppState::still_admits`, `Database::check_caller`), by its id and the hash of the token the request
  presented, as every write does. When it is gone the place is refunded on every count and the answer is
  401, the same for a right and a wrong password. The place comes first, so an attempt that passes the
  look-up was counted before the count was forgotten: no order of requests gives a second round.
  The confirmation of an authenticator needs no look-up of its own, because its code is checked inside
  the write transaction, which starts with one.
- An attempt whose password is being hashed at the moment the session ends is still booked. It was
  counted, and it is a guess.
- **The count is forgotten in the same job as the commit**, not after it in the request, so a client that
  hangs up in between does not keep it.

## Addendum: a client that hangs up during the look-up (2026-12-23, #354)

- **Until the check begins, a dropped attempt is given back.** The addendum above refunds the place when the
  session is gone, but a client that hung up during the look-up booked a failure, also for a session that
  had ended. The place is now an `UncheckedAttempt` until the password or the code is about to be
  checked, and dropping that gives it back on the address and on both counts of the account. It holds
  its places meanwhile, so parallel requests get no more attempts than before.
- **From the check on, a drop counts as a failure**, as before, so nobody gets a free guess by hanging up.
  The check of a password takes a `Reservation`, and only `UncheckedAttempt::checking` makes one of it,
  so the compiler refuses a check with a place that would be given back.
- **Corrects "the confirmation of an authenticator needs no look-up of its own".** It has one now, before the
  write that checks the code. Without it a hang-up while the write waited for its turn could not be told
  from one after a wrong code. A session that ends between the look-up and the check can still have a
  failure booked by a hang-up, like an attempt whose password is being hashed at that moment.
