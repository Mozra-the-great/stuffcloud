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
