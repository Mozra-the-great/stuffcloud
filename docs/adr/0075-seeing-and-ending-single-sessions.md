# ADR 0075: The owner sees the own sessions without a device, and ending a single one needs a step-up

- Status: Accepted
- Date: 2026-12-26
- Decided in: issue [#512](https://github.com/Mozra-the-great/stuffcloud/issues/512)
- Supersedes the closed list of routes with kept places in number 3 of the addendum to [ADR 0070](0070-limits-of-connections-and-slow-clients.md): two more routes have them. Its numbers and
  everything else stay

## Context

- Until now somebody could sign out here or everywhere. Nobody could see how many sessions there are, and an admin could end the sessions of a person only by disabling the account.
- Whoever looks at such a list may have a thief in the account. The thief sees the same list and has the same buttons.
- A session is a row in `sessions` that keeps its place when it gets new tokens (after a step-up, for example). Its number in the database would tell how many logins the instance has had.

## Decision

1. **An entry has a random id, when it began, when it was last used, how the person signed in** (`password`, `passkey`, `provider`) **and whether it is the one that asks.** The id is made for this list only. It is not the secret or its hash, nothing is
   derived from it, and it stays the same when the session gets new tokens. A session that is older than this change has no way of the login.
2. **No browser, no device and no address are stored.** The browser names itself, so a thief can send the name that the owner's browser has, and a list that calls the thief "Firefox on Windows" makes the owner feel safe. It would also be more data
   about people than the server has needed so far. The page says that the times and the way of the login are what there is to go by.
3. **"Last used" is exact to a minute.** The time was already written at most once a minute for the idle timeout, and the list adds no write.
4. **`GET /api/v1/account/sessions` takes a session and no API token.** It tells when somebody is there, and no right of a token says that. The list has no pages: every way to log in ends the oldest session beyond
   `STUFFCLOUD_SESSION_MAX_PER_USER` (10, at most 1000).
5. **`DELETE /api/v1/account/sessions/{id}` needs a step-up.** Without one, somebody with a stolen session could end every new session of the owner as it appears and keep their own. Signing out here and everywhere stay without a step-up, because they end the
   session of the thief too. The page therefore has "Sign out everywhere" next to the list, the question and the confirmation, with a sentence that says what it ends.
   - The id of somebody else, one that never was and one that is no id are the same `404`.
   - The own current session can be ended here too. That is a sign-out: the cookies go, and the audit log has `session.ended`. Any other has `session.ended_remotely`.
   - A request of the ended session that is under way writes nothing any more and gets a `401`, as after signing out everywhere (#327).
6. **`DELETE /api/v1/admin/users/{login}/sessions` ends all sessions of a person** and leaves the account as it is. It needs `admin:users:write` and a step-up from a session. API tokens and edit links go along only on request (`revoke_tokens`, `end_edit_links`), as
   when somebody signs out everywhere. The own account is refused with `409 own-account`, because signing out everywhere is there for it. A service account has no sessions and is a `404`. An admin does not see the list of somebody else: when a person is
   there is their own business, and ending all is enough for the purpose.
7. **Both have the kept places of ADR 0070**, with the same numbers: they take no body, and they are what somebody reaches for while an account is being flooded.
8. **No mail.** A mail tells the owner of something that lets somebody in (ADR 0040, ADR 0042). An ended session lets nobody in, and whoever used it sees the login page at the next click. The audit log has who did it.
9. **The same from the host**: `stuffcloud-app session list|end|end-all <login>`.

## Consequences

- Positive: somebody who forgot to sign out elsewhere ends that one session and stays signed in here.
- Positive: an admin can throw out whoever is in the account of a person without locking the person out.
- Negative: two logins of the same kind in the same minute look the same. "This session" marks the own one, and signing out everywhere needs no choice.
- Negative: **wrong passwords in a stolen session can hold up the confirmation of the owner.** They count for the account and not for each session ([ADR 0027](0027-throttle-count-of-a-session.md)), for up to 15 minutes. What works all the same:
  - signing out everywhere from any session that is still open: it needs no confirmation, ends the thief's session and forgets the count of the sessions;
  - a login with a passkey, or through the provider: neither asks for the counts of the account. The first is a step-up for five minutes. The second only when the provider says that the person has just logged in there;
  - a password reset, or an admin who ends the sessions: the thief is out.
- Negative: **a new login with the password is no sure way out.** Wrong confirmations count for the logins of the account as well (ADR 0027), so from an address without a successful login in the last 30 days, or after a restart of the server, the right password is
  refused like a wrong one for up to 15 minutes. That stays so for this time after signing out everywhere or a reset, but the thief is out by then. Tests: `a_thief_who_blocks_the_confirmation_does_not_stay`, `a_thief_can_hold_up_the_login_from_a_new_address`.
- Negative: **a copied cookie is no entry of its own.** The thief then uses the very session of the owner, and both see one entry, "This session". The list looks clean. The page says so, and signing out everywhere ends that session too.
- Negative: somebody with an old stolen session now sees when the owner is active and how they log in.
- Negative: `session end-all` on the host is a process of its own and cannot clear the counts in the memory of the running server. The admin area and the API do.
- Negative: a stolen session that itself logged in or was confirmed within the last five minutes can end other sessions. It could already do more than that in this time.

## Alternatives considered

- **The hash of the token, or something derived from it, as the id**: it changes with every rotation, and a value that is made from a secret would leave the database.
- **Ending a single session without a step-up, as signing out**: see decision 5.
- **Ending only sessions that are older than the own one**: a thief who waits long enough has the older one, and the owner logs in anew to act.
- **The browser as the person's own note** ("name this session"): nobody names a session before it is needed.
- **A count of wrong confirmations for each session**: rejected in ADR 0027, because each session of a thief would bring new guesses.

## Links

- SPEC sections 6 and 10; ADR 0027 (throttle), 0033 (administration of accounts), 0040, 0042 (mails), 0045 (export), 0070 (places).
