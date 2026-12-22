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
