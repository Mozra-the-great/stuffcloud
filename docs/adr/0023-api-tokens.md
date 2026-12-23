# ADR 0023: API tokens and service accounts

- Status: Accepted
- Date: 2026-12-10
- Decided in: issue [#38](https://github.com/Mozra-the-great/stuffcloud/issues/38) (A-08),
  [SPEC 10.4](../SPEC.md#104-tokens-and-service-accounts), [10.7](../SPEC.md#107-bootstrap)
- Supersedes: nothing. It fills in decision 5 of [ADR 0010](0010-api-first-and-configuration-as-code.md)
  (automation without a browser) and uses the central authorisation of the A-07 addendum of
  [ADR 0005](0005-auth-model.md) and the step-up of [ADR 0020](0020-second-factor-and-step-up.md).

## Context

stuffcloud must be operable without the web UI (ADR 0010): the CLI, Ansible and CI jobs need a
credential that is not a browser session. SPEC 10.4 fixes the scopes (`<area>:<read|write>`) and
says that a token never exceeds its owner, issues only a subset of its own scopes and, with an
admin scope, expires within a maximum the admin sets. Expensive to reverse are: the format and
storage of the secret, how a token is looked up on every request, what may issue which token, and
how the operator gets the first credential of an automated deployment.

## Decision

1. **A secret is `sct_` and 64 lowercase hex digits of 32 random bytes** from the operating
   system's CSPRNG. The prefix makes a leaked secret recognisable to secret scanners and people;
   the first 12 characters (`sct_` and 8 hex digits, 32 of the 256 bits) are the token's visible
   prefix, stored in clear and shown in every listing so a person can tell which token a secret is.
   A secret supplied from outside (the bootstrap token) must parse and look random (at least eight
   distinct hex digits).
2. **Stored as SHA-256 of the 32 bytes, never the secret.** It is the same domain-free SHA-256 as
   the session and reset tokens (A-02): at 256 bits of entropy no salt or stretching is needed, and
   the call site is the reviewed one of `scripts/ci/check_crypto.py`. A copy of the database holds
   no usable token. The secret is shown once, in the answer that created (not a dry run) or rotated
   the token; `Debug` of the secret and of those answers prints a placeholder, and no log line,
   audit row (internal ids only), problem detail or metric contains it (a redaction test sends a
   valid, an unknown and a just-issued secret through a real server).
3. **No cache.** Every request with `Authorization: Bearer` looks the hash up in the database, so
   a revoked, rotated or expired token is refused at its next request (401). A well-formed Bearer
   value that is no live token never falls back to the session cookie. `last_used_at` is written at
   most once a minute per token, and never for an unknown or expired one, so random tokens cannot
   make the server write.
4. **A resource keyed by owner and name.** `PUT /api/v1/tokens/{name}` with `{scopes, expires_at}`
   creates (with a new secret) or changes a token idempotently, with `If-Match`/`If-None-Match`,
   `?dry_run=true` and RFC 9457 problems; its entity tag comes from owner, name, scopes and expiry,
   so a rotation keeps it. `POST .../rotate` makes a new secret, `DELETE` revokes (deletes the row).
   Admins have the same operations below `/api/v1/admin/users/{login}/tokens` and a list of every
   token (`admin:tokens:*`). An account holds at most 100 tokens.
5. **What may issue what is one rule in `core`** (`check_grant`), asked by every create, change
   and rotation: a token grants only scopes it has itself (its scopes within its owner's role) and
   never outlives itself; a browser session grants what its account may do; every scope must be
   within the owner's role; a token with an admin scope (`admin:*`, `moderation:*`) has an expiry
   within the maximum of the settings group `tokens` (`admin_max_days`, 1 to 365, default 90). A
   rotation is checked like issuing the same token anew, and bound to the entity tag the check saw,
   so a narrow token cannot mint a secret for a wider one. Admins issue tokens for service accounts
   only; a person's tokens are made by the person (an admin may read and revoke them).
6. **Issuing needs a fresh step-up from a session, never from a token** (`Requirement::Issue`):
   creating, changing and rotating are declared in the route table with it; `decide` answers a
   session that has not confirmed its password in the last five minutes with `step-up-required`
   and lets a token pass with the scope. A token never satisfies a `StepUp` route (password,
   second factor). Reading and revoking need only the permission.
7. **A pace per token, in memory.** 10 requests a second on average, up to 300 at once
   (`TOKEN_PACE`, a generic cell rate), kept per token id in a bounded table (50 000 entries; idle
   ones are swept with the periodic purge); beyond it 429 with `Retry-After`. A restart forgets
   it; the limit protects the instance from a runaway client, not against an attacker with many
   tokens (the account limit and the login throttles do that).
8. **Service accounts** are accounts of kind `service` with a role, created by admins
   (`/api/v1/admin/service-accounts/{login}`, `admin:users:*`): no password, no session, no second
   factor, tokens only. Deleting one revokes its tokens. A person's login name is refused (409).
9. **The bootstrap token** (SPEC 10.7): on the first start, `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE`
   names a file with a secret the operator made; the app creates the service account
   `STUFFCLOUD_BOOTSTRAP_TOKEN_LOGIN` (default `automation`, role `admin`) and its token
   `bootstrap` with `STUFFCLOUD_BOOTSTRAP_TOKEN_SCOPES` (default every `<area>:write`) expiring
   after `STUFFCLOUD_BOOTSTRAP_TOKEN_DAYS` (default 90), in the bootstrap transaction, checked by
   the rule of decision 5 (the same bootstrap file may set the `tokens` group). The secret is
   stored as its hash; later starts ignore the variable with a log line. A plain
   `STUFFCLOUD_BOOTSTRAP_TOKEN` variable is refused: a secret is never an environment value.
10. **The host command line covers every operation now** (`stuffcloud-app token ...`,
    `service-account ...`), acting as the operator on the host's database, with the same
    documents as JSON on stdout; a secret is never an argument. A test keeps the commands in step
    with the OpenAPI document. The `stuffcloud` client over the API (H-13, #57) takes them over.

## Consequences

- An automated deployment has a credential from its first start without a browser, and the
  operator controls its secret (for example from a secret store into a file).
- A token lookup is a database read on every request; the one write a minute per token is the
  only write. The pace table is per process; a second app process would have its own.
- Lowering the maximum of admin-scoped tokens does not cut existing tokens short; they keep
  working until they expire, and a rotation asks for a new expiry first.
- The secret format is part of the API: changing the prefix or the length needs a new format next
  to this one.

## Alternatives considered

- **Signed tokens (JWT, PASETO) without a lookup**: no revocation without a deny list, and the
  deny list is the lookup again. Rejected.
- **Argon2id for token hashes**: costs a hash per request and protects nothing at 256 bits of
  entropy. Rejected.
- **A cache of valid tokens**: a revoked token would keep working for the cache's lifetime;
  SQLite reads by a unique index are cheap. Rejected.
- **Letting admins issue tokens for persons**: an admin could act as any person through a token
  the person never saw. Rejected; admins act on service accounts and may revoke any token.
- **The bootstrap secret generated by the app and printed to the log**: logs are not a secret
  store. Rejected; the operator supplies it in a file.

## Addendum: provenance, cascading revocation and the credential in the audit log (#299)

The review of A-08 found that a leaked token could outlive its own revocation through the tokens
it had made, that the audit log could not tell a person's own write from one by a token of
theirs, that an account's tokens could only be revoked one by one, and that a time-limited token
could ask for a lasting interactive session of a person. This addendum fills the gaps; it changes
no decision above.

1. **A token records who made it.** `api_tokens.issued_by_token_id` (migration 0009, a foreign key
   to the same table with `ON DELETE CASCADE`, an index for the lookups of children) holds the id
   of the API token whose request created the token; it is `NULL` for a token made by a browser
   session, the host command line, the bootstrap, or before the column existed. It is set when a
   token is created and never changes: a `PUT` of an existing token, a rotation or a narrowing
   keep it. `meta.issued_by` shows it in every token document and list. A token that is revoked
   while a request made with it is still running makes no token (401, no row).
2. **Revoking, rotating or narrowing the issuer revokes what it made.** The invariant after
   decision 5 is that a child lies within its issuer (its scopes are a subset, it expires no
   later: `within_issuer` in `core`, the rule of `check_grant` read the other way, with a property
   test that every grant the rule allows lies within it). The invariant is kept when the issuer
   changes: revoking it revokes every descendant, directly and through others; a rotation revokes
   the descendants too (the old secret may have been leaked, and so may what it made) and keeps
   the token; a change that narrows it (fewer scopes or an earlier expiry) revokes exactly the
   children that no longer lie within it, with their descendants, and leaves the others alone;
   a change that does not narrow it revokes nothing. Expiry works the same way: an expired token
   is dropped on its next lookup or purge with what it made, as `token.expired`, one row each.
   A child normally expires no later than its issuer; one whose expiry was lifted afterwards
   (a change by its owner's session, which the issuer's limit does not bind) is a live token
   whose issuer is gone, and it goes with the issuer, audited, rather than by the foreign key's
   cascade without a row: a token never outlives the token that made it. Each token that goes is
   deleted explicitly and audited as `token.revoked` (a recursive query lists them, the foreign
   key's cascade is only the safety net), and the answer lists them as `cascaded` (absent when
   there are none; expired ones are not listed). A dry run lists them and revokes none. A rotation
   by a person's own session of a token that made others is therefore not free: the automation
   that minted a child with it must mint it again, which is the intended trade.
3. **Revoke all tokens of an account**: `DELETE /api/v1/tokens` (own account, `tokens:write`) and
   `DELETE /api/v1/admin/users/{login}/tokens` (`admin:tokens:write`), `stuffcloud-app token
   revoke-all <login>` on the host. They revoke every token of the account and everything those
   made, also for other accounts, answer `{dry_run, revoked, tokens}` (documents, never
   secrets), take `?dry_run=true` and are idempotent (none left: 200 with an empty list; an
   unknown account: 404). A token may call the own route: it revokes itself too, and its secret
   is refused from the next request on. They need no step-up: revoking only takes away, as for a
   single token (decision 6). The collection has no `PUT`, so no `ETag` or `If-Match`: the
   operation is not a write of a resource's shape.
4. **What else revokes tokens.** Redeeming a password reset revokes every token of the account
   with what they made: a reset says the account may be in someone else's hands, and the person
   starts from a clean slate (their own sessions end too). A password change by the person does
   **not**: they know the password, a token is their automation, and revoking it would break a
   deployment for a routine change; they have the route above. "Log out everywhere" keeps the
   tokens by default for the same reason and takes them along with `?revoke_tokens=true`
   (`DELETE /api/v1/auth/sessions`; any other parameter or value is a 400, so a mistyped flag
   never leaves tokens alive); the answer counts them (`revoked_tokens`). Deleting a service
   account already revoked its tokens (decision 8) and now takes what they made too.
5. **The audit actor names the credential.** Every write whose actor was `user:<id>` is recorded
   as `user:<id>/session` or `user:<id>/token:<token id>` (internal ids only, as before): the
   resource writes of the settings, the token, service-account and invitation routes, the issue
   of a reset link, and the revocations above. A leaked token is thereby traceable to the token
   to revoke, and a person's own writes differ from those of a token of theirs. Security events
   of the session itself (login, logout, refusals) keep `user:<id>`, as do the revocations of a
   password reset (the account has no session then); the host command line and
   the background jobs have no actor, as before.
6. **A reset link is issued by a session that has just proved the password, never by a token.**
   `POST /api/v1/admin/users/{login}/password-reset` is `StepUp(admin:users:write)`: a link
   turns whoever holds it into an interactive session of the person, which a token limited in
   scope and time must not be able to ask for (a stolen admin token would be a path to every
   person's account). The route for a link of an admin account stays refused on the API (the
   host command line only). The decision is [ADR 0025](0025-step-up-for-admin-reset-links.md),
   which supersedes decision 10 of ADR 0020 in part; the permissions document and the matrix
   test state it.
7. **Alternatives rejected**: revoking only the issuer and leaving the children (the leak then
   survives through them); tracking provenance only in the audit log (it cannot be queried by a
   revocation); revoking all tokens on a password change (breaks automation on a routine change,
   and the person has the explicit routes); a `PUT` on the collection to make "revoke all" a
   resource (it is an action, not a shape).

## Addendum: guesses, a full pace table, unknown scopes and the bootstrap file (#300, #306)

The review of A-08 left gaps in how tokens behave under load, after a rollback and when a write
fails. This addendum fills them; it changes no decision above.

1. **Unknown tokens are throttled per client address** (`TOKEN_GUESS_RULE`). A Bearer value that
   parses costs a database lookup. After 20 free ones that were no live token the address waits, 1
   second doubling up to 1 minute, forgotten after an hour (429 with `Retry-After`, metric reason
   `token_guesses`). Lookups that are running count until they are decided; one that finds a live
   token, or fails on the server's side, counts nothing. The count is its own: a script with an
   expired token does not hold back the logins behind the same address, nor the other way round.
2. **A stranger cannot lock out a valid token with it.** Many clients can share one address (a NAT,
   a proxy that is not listed). When the address has to wait, the app compares the hash of the
   presented token with the hashes of all live tokens, which it reads from the database at most
   once a second and only in this case. A token that is not among them gets the 429; one that is
   goes on to the normal lookup. This is not the cache that decision 3 rejects: being in the set
   accepts nothing, so a revoked token still fails at its next request. The price is that a token
   made less than a second ago may get a 429 at an address that is over its limit.
3. **A full pace table never admits uncounted requests** (decision 7). The tokens without a place
   share one pace. A full table is searched for idle tokens at most once a second instead of on
   every request.
4. **The limit of 100 tokens counts live ones.** An expired token that waits for the purge is in no
   list, so it takes no place either.
5. **A stored scope that this build does not know grants nothing** and breaks nothing: after a
   rollback from a newer release the token is still listed, can be revoked and keeps its known
   scopes. Nobody is shown the unknown scope, so nothing may bring it back unseen: a `PUT` or a
   rotation removes it from the row (a `PUT` of the same known scopes is therefore a change), and
   narrowing the issuer revokes a child that has one. A request that names an unknown scope is
   refused as before.
6. **Recording the last use is best effort.** When the write of `last_used_at` fails, the token is
   accepted, the time stays as it was, and the log says so at most once a minute.
7. **One subset rule.** `scope::beyond` says which scopes a holder lacks; `check_grant` and
   `within_issuer` (decision 5 and the addendum above) both ask it.
8. **The bootstrap file** (decision 9). A secret file is read up to 4096 bytes; a larger one is an
   error (this holds for the `_FILE` variant of every secret). A file that group or others can
   access gets a warning at every start, not an error: some secret stores mount files with fixed
   modes. A missing file stops only the first start, so the secret of a live admin token need not
   stay on the disk. The check that the secret looks random (decision 1) also refuses bytes that
   count up or down in equal steps, which is the example of the API documentation, and a second
   half that repeats the first.
9. **A token may revoke its siblings, also broader ones: intended.** With `tokens:write` a token
   deletes any token of its account, as `DELETE /api/v1/tokens` does for all of them. That takes
   access away and gives none, and an automation that finds a leak must be able to act on it. A
   stolen token can thereby disturb the account's other automations; the audit log names it, and
   whoever wants to exclude that leaves `tokens:write` out. Changing or rotating a sibling is
   refused (#317, ADR 0025 addendum), because that could give access.
10. **Alternatives rejected**: a throttle by address alone (a stranger locks out everybody behind
    the address); none, because 256 bits cannot be guessed (the lookups still cost, and one
    connection serves the whole database); a cache of valid tokens (decision 3); refusing tokens
    without a place in a full pace table (whoever fills the table would lock out the others).

## Addendum: bounded rows, the example secret and session cookies (#337, 2026-12-23)

The verification of #300 and #306 left these points. No decision above changes; points 2, 4, 6 and 8
of the addendum before this one are made more exact.

1. **An account never has more than 100 rows, expired ones included.** Only live tokens counted, so
   whoever made tokens that live for a second filled the table until the purge. Every create now first
   deletes the account's expired tokens (each audited as `token.expired`, with what it made, as the
   purge does) and then counts all rows. This bounds the rows in every order of requests without a
   second limit. Expired tokens that the sending token descends from stay: a sender whose issuer
   expired works until the purge finds the issuer, as before, so that issuer takes a place meanwhile.
2. **The purge goes in batches of 100 tokens**, each a transaction of its own, with 10 ms after each
   in which the one connection is free for the requests that wait.
3. **A token with the documented example secret is revoked at the start.** Earlier releases accepted
   it as the bootstrap token, so an instance may have an admin token that everybody knows. The start
   compares hashes, revokes the token with what it made and its invitations (audit `token.known_secret`,
   then `token.revoked`), logs an error that says what to do, and goes on. Refusing to start was
   rejected: it takes the sites offline, and the credential would live on until somebody finds
   the way to remove it. Nobody is locked out: the host's command line makes a new token.
4. **`looks_random` has general rules, not a list.** It refuses fewer than 8 distinct hex digits, any text
   of up to 32 digits that is repeated, bytes in equal steps, and the example with at most 8 of its 64
   digits changed. A random secret is refused with a probability below 1.3e-19: C(16,7) * (7/16)^64 =
   1.2e-19 for the digits (the 10^-30 stated in the code before was wrong), 3.2e-39 for the repetitions,
   5.7e-73 for the steps and 9.9e-59 for the example. Typed values that follow no such rule
   pass; the check catches mistakes and does not measure entropy.
5. **The write of the last use never waits for a lock.** It waited up to 5 seconds for another process,
   with the one connection in its hands, at every request with a token. It now fails at once and
   the next request tries again. All other writes keep the 5 seconds.
6. **A token that this server makes or rotates works at once** also at an address over its limit: the
   hashes of the live tokens are discarded. Their age counts from the end of the read. A token made by
   the host's command line may still wait a second there.
7. **After the first start nothing about the token file stops the app.** An empty, too large, unreadable
   or invalid file gets a warning; before the first start it is refused as before. The variables next
   to it (login, scopes, days) are checked at every start.
8. **A pace survives a clock that is set back.** The state of a token is never further ahead than a spent
   burst, so the wait is at most one interval.
9. **Session cookies get no such throttle.** A random session cookie costs one read by a unique index and
   no write, and 256 bits cannot be guessed. The same read is free for anybody anyway: with a
   token (20 per address) or, at the same cost, through the public routes that read the settings. A
   browser with an old cookie is ordinary (every ended session leaves some), so a count per address
   would hold back honest people behind a NAT, and sparing them would take a second set of hashes in
   memory, for sessions that change with every login and rotation. Floods of whole requests are the
   business of the reverse proxy, which sees them before they cost anything.

## Addendum: tokens that go with a create, and the command line before the first start (#348, 2026-12-23)

1. **A create names the live tokens it ends.** It deletes the account's expired tokens with what they made
   (point 1 of the addendum before this one). A child whose expiry a session had lifted outlives its
   issuer on paper and still worked; it went with it without a word. It is now in `cascaded` of the
   answer and of the dry run. The audit log had it already (`token.expired`).
2. **The host's command line writes no token and no service account before the first start has
   succeeded.** The bootstrap fills only an empty database. A `service-account put` after a first start
   that had stopped at its bootstrap file made the database count as used, and the corrected start
   left the instance without its first admin, its token and its settings. The commands now refuse as
   long as the bootstrap is still to come, a dry run included; they still read. A database that holds
   data, with or without the record of a bootstrap, can be written as before, so a repair stays
   possible, and `reset-link` and `2fa-reset` need an account and thus never meet this case.
   *Rejected:* only naming the consequence in the error of the failed start, because whoever does not
   read it ends up without an admin all the same.

## Addendum: revoking or rotating an expired token (#357, 2026-12-23)

1. **"Not found" has no side effect.** Revoking or rotating an expired token answered 404 and deleted it
   with everything it had made, also a child that still worked because a session had lifted its expiry.
   The row now stays for the purge or for the next create of the account, which names such a child.
   Until then the expired token is refused, is in no list, and takes neither its name nor a place.
2. **`cascaded` may name a token of another account**, in the answer of a create too, when the caller's
   expired token had made it (an admin's token makes tokens of service accounts). That is meant: the
   caller's write ended that token, and the answer to a revocation names the same ones.

## Addendum: what the token routes refuse leaves a trace (#367, 2026-12-23)

1. **A refusal because of who asks is counted and audited** like a refusal by the guard: every one in
   `stuffcloud_auth_rejections_total{reason}`, and an audit row `access.denied` (`token`, `use:<rule>`, actor
   `user:<id>`) at most once a minute per account and rule. A stolen token that tried to rotate or widen
   tokens it did not make was refused, and nobody saw it. The rules are:
   - `foreign_token`: a token changes or rotates one that it did not make;
   - `beyond_issuer`: the token asked for has scopes that its issuer lacks, or would outlive the API token
     that asks. The second is answered 422, before anybody looks who made the token to rotate, so without
     it an expiring token could try every token that does not expire and leave nothing;
   - `issuer_narrowed`: the token asked for lies beyond the sending token as it is when the write runs
     (its expiry was shortened meanwhile, or the other token was widened). When it lost a permission, that
     is `permissions_reduced` as before, and only that;
   - `person_token`: the admin routes were asked to issue a token of a person.
2. **Once per operation, in the job of the write**, so a dry run counts, and so does a client that hangs up.
   The row holds internal ids and the name of the rule, nothing from the request. The host's command line
   has no caller and records nothing.
3. **Not recorded** is what is refused whoever asks: a rule of the token itself (an expiry in the past, an
   admin scope without one or beyond the maximum, a scope beyond the owner's role), 404, 409 and 412. These
   are mistakes, and they come before or instead of the question who made the token.

## Addendum: the row of a refusal names the token (#383, 2026-12-23)

**Replaces** the actor in point 1 of the addendum before, and the sentence of the addendum for #299 that
refusals keep `user:<id>`. The row `access.denied` of a request with an API token has the actor
`user:<id>/token:<token id>`, whether the guard or the write refused it: the owner of ten tokens has to know
which one to revoke. A session stays `user:<id>`. The limit stays one row a minute per account and rule, so
that many tokens do not make many rows: a second token of the account that is refused for the same rule in
that minute is only counted.
