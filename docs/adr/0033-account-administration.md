# ADR 0033: Account administration: role and state as one resource, the last usable admin stays

- Status: Partly superseded by [ADR 0037](0037-former-admins.md) (decision 7: which links, tokens and invitations
  end with a role change)
- Date: 2026-12-23
- Decided in: issue [#39](https://github.com/Mozra-the-great/stuffcloud/issues/39) (A-09),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication),
  [SPEC 10](../SPEC.md#10-api-and-cli)
- Follows [ADR 0010](0010-api-first-and-configuration-as-code.md) (resources),
  [ADR 0005](0005-auth-model.md) (a local break-glass admin), [ADR 0023](0023-api-tokens.md),
  [ADR 0025](0025-step-up-for-admin-reset-links.md) and
  [ADR 0026](0026-step-up-for-mail-and-sign-up-settings.md) (what a token must not reach),
  [ADR 0031](0031-passkeys.md) (passkeys)

## Context

An admin could invite people and issue reset links, but not see the accounts, change a role or
shut an account out. The store had a role change (`Database::set_role`) that no route and no
command called. The admin UI (#39) needs both, and ADR 0010 asks for the API and the command line
first. Three things can go wrong here for good: an instance without an admin who can log in, a
"disabled" account with a way in left open, and a stolen token that makes a lasting admin.

## Decision

1. **One resource per person**, keyed by the login name: `/api/v1/admin/users/{login}` with the
   writable shape `{ "role", "state" }`, `state` being `active` or `disabled`. `PUT` changes and never
   creates: an account begins with an invitation, a registration or the bootstrap, because it needs a
   password that only the person knows. Deleting an account and its data is
   [#41](https://github.com/Mozra-the-great/stuffcloud/issues/41). A service account is not here (404):
   it keeps its own resource, has no state and is deleted instead.
2. **The last usable admin stays.** A usable admin is a person with the role `admin`, active, with a
   password: the local break-glass admin of ADR 0005. Service accounts (their tokens expire and log
   nobody in), disabled accounts and accounts without a password do not count; a passkey does not replace the
   password here, because it is bound to the host of the app address and is dead when that changes. A write that would take
   the last one is refused with `409 last-admin`, for the API and for the host command alike. The check
   and the write are one immediate SQLite transaction, so two admins who remove each other at the same
   moment, in one process or two, leave one.
3. **Nobody changes their own account** through the API (`409 own-account`); another admin does, or
   the operator on the host. A change of one's own role ends one's own sessions in the middle of the
   work, is nearly always a mistake, and would let a hijacked session lock its owner out. Sending the
   own account back unchanged is `unchanged`, as for every resource. When both rules apply, the answer
   names the last admin, because that is the one that needs another person first.
4. **Disabling ends everything at once**, in the transaction that disables: the sessions, the API
   tokens with everything they made (also for other accounts), open sign-in challenges, the reset link, the
   reset links the account issued for others (whoever holds one gets into that account)
   and the pending invitations the account created. What it made with a session and what belongs to the
   instance, such as service accounts and their tokens, stays. **Enabling gives nothing of it back**:
   the password, the authenticator and the passkeys work again, everything else is made anew.
5. **A disabled account looks like a wrong password.** Its password is read as if there were none, so
   the login does the work of an unknown account (one Argon2id check against the dummy hash), counts in
   the same throttles and gives the same answer. The rule sits below every way in rather than in each of
   them: the one function that starts a session refuses a disabled account whatever proved the person
   (a passkey, later OIDC), a token is not written for one, and no reset link is issued
   (the admin gets `409 conflict`; the public request by mail answers as always). A login whose
   password was already checked when the account was disabled fails too. A right passkey of a disabled account
   is answered and counted exactly like one that was removed, and its counter does not move. Open passkey
   ceremonies need no rule of their own: a second step ends with its sign-in challenge, a step-up and a
   registration with their session, a login that names nobody is checked when it is finished.
6. **A change needs a session that just proved its password**: `Requirement::StepUp(admin:users:write)`,
   never an API token. Whoever makes an admin makes a lasting one, so a token with `admin:users:write`
   would otherwise be a way round ADR 0025. It covers every write of the resource, disabling included,
   for the reason of ADR 0026: one requirement per route, no rule inside a handler. Reading needs
   `admin:users:read`, which a token may have.
7. **The role change follows the rules that exist** (ADR 0023, 0025, #307, #320): sessions and
   challenges end, a reset link that is not the operator's goes on a promotion to admin, the links an admin
   issued for others go with the role, and tokens
   made beyond the lower role go. A dry run runs all of it and rolls back, so its answer says how many
   sessions, tokens and invitations would end.
8. **The list** is a page of at most 200, ordered by login name, continued with `after=<login>` and not
   with an offset, so an account that appears or goes moves no other one over an edge. The search is a
   text of at most 254 bytes compared with `instr`: no character of it is a pattern, and there is nothing
   to escape. It walks the unique index of the login names and reads each account at most once. That
   needs no search index: a search that finds nothing took 4 ms with 10 000 accounts and 77 ms with
   100 000 (unoptimised build, one laptop), and an instance has far fewer. The query is strict: an
   unknown, repeated or invalid parameter is a 400, never a list that looks filtered.
9. **The audit log says what changed.** `user.role_changed`, `user.disabled` and `user.enabled` carry the
   value `before` and `after` in columns of their own (names from a fixed set, nothing a person typed),
   with the actor and the account by internal id as everywhere.
10. **The operator has the same operations** on the host: `stuffcloud-app user list|get|put`, without an own
    account to protect but with the rule of the last admin. A test keeps them in step with the OpenAPI
    document.

11. **A refused change leaves a trace** ([ADR 0023](0023-api-tokens.md), addendum #367): `last-admin` and
    `own-account` are counted in `stuffcloud_auth_rejections_total{reason}` (`last_admin`, `own_account`) and
    audited as `access.denied` (`admin:users`, `write:<rule>`), at most once a minute per account and rule.
    ADR 0023 leaves a 409 out as a mistake; here it is what an attempt to lock the owner out looks like.

## Consequences

Positive
- No order of role changes and disabling, parallel or not, leaves an instance that needs its database
  edited (a property test runs random orders).
- "Disabled" means shut out at the next request, and a new way to log in cannot forget the rule.

Negative
- The only admin cannot step down without making another one first, not even on the host.
- An admin without a password (passkey only, or OIDC when it comes) does not count: an instance keeps one
  local admin, as ADR 0005 requires.
- A token with `admin:users:write` can still make a service account with the role `admin` (ADR 0023).
  That is no person's session, it is audited, and it cannot use this resource, because only a session
  with a step-up can.

## Open points

- The audit log over the API and its retention, the tool toggles and the mark for resources that are
  managed as code (open point of ADR 0010) are the second part of the API of #39.
- Deleting an account ([#41](https://github.com/Mozra-the-great/stuffcloud/issues/41)) and removing a password
  have to ask the same rule of the last admin. The deletion does:
  [ADR 0045](0045-export-and-deletion-of-an-account.md).

## Alternatives considered

- **Two routes for actions (`POST .../disable`, `POST .../role`)**: no `If-Match`, no dry run and no desired
  state for a configuration file (ADR 0010). Rejected.
- **`disabled` as a fourth role**: loses the role, so enabling would have to guess it. Rejected.
- **Keep sessions and tokens and refuse them while the account is disabled**: enabling would bring a stolen
  token back to life. Rejected.
- **An answer "this account is disabled" at the login**: tells a stranger with a list of names which accounts
  exist. Rejected; the admin tells the person.
- **Allow a token to disable (it only takes access away)**: the requirement would depend on the body, against
  A-07, and a stolen token could shut every other admin out. Rejected.

## Links

- `crates/core/src/admin_account.rs`, `crates/db/src/admin_accounts.rs`,
  `crates/db/migrations/0014_account_administration.sql`, `crates/app/src/admin_accounts.rs`,
  `crates/app/src/cli_user.rs`, `crates/app/tests/integration/users.rs`, `docs/api/problems.md`
  (`last-admin`, `own-account`), `docs/api/permissions.md`

## Addendum: what a change names, and invitations (2026-12-23, #39)

- The answer to a change of a role or state counted the tokens it ends. It names them now
  (`affected_tokens`: owner, name, scopes, never a secret), also in a dry run, so an admin sees before the
  change whose automation stops. A change of the role of a service account names the tokens
  that its tokens made beyond the new role; its own stay, asleep where the role does not reach (ADR 0025).
- The list of invitations says who made each one: `created_by`, the login name, and `actor`, the credential as
  the audit log names it. Whoever reads it has `admin:users:read` and sees the accounts anyway; the token is
  named by its internal id only.
- The operator makes, lists and revokes invitations on the host (`stuffcloud-app invitation ...`). Such an
  invitation has no maker, so no demotion or disabling takes it along; it ends by its expiry or by hand.
- The mark "managed as code" of the open points is decided in ADR 0010, addendum "managed as code".

## Addendum: the sites of a disabled account (2026-12-24, #47)

- There were no sites when this was written. Disabling an account takes its sites offline, and enabling it brings them back as they
  were: they are the one thing that comes back, because nothing is written to them. Decided in
  [ADR 0050](0050-routes-follow-the-database.md), decision 11.
