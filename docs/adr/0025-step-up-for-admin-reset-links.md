# ADR 0025: Step-up for admin reset links

- Status: Partly superseded by [ADR 0035](0035-audit-log.md) (the addendum for #320 in part: the row of an
  invitation is purged by age, later than any invitation lives) and [ADR 0036](0036-former-admins.md) (the same
  addendum, decision 2 in part: own tokens of a demoted person are revoked)
- Date: 2026-12-10
- Decided in: issue [#299](https://github.com/Mozra-the-great/stuffcloud/issues/299) (follow-up of
  the A-08 review), [SPEC 6](../SPEC.md#6-users-roles-and-authentication)
- Supersedes: decision 10 of [ADR 0020](0020-second-factor-and-step-up.md) in part (the admin reset
  link keeps no step-up). The A-03 rule of [ADR 0005](0005-auth-model.md) (an admin account gets no
  reset link through the API) and the rest of ADR 0020 stay.

## Context

`POST /api/v1/admin/users/{login}/password-reset` issues a link that sets a new password for an
account and ends its sessions. Decision 10 of ADR 0020 left it without step-up, because step-up
would not help against a stolen admin token, which can never pass it. That was written before API
tokens existed. With them (A-08, [ADR 0023](0023-api-tokens.md)) a token limited in scope and time
that holds `admin:users:write` could ask for a link, and whoever holds a link becomes a lasting
interactive session of a person. A stolen or leaked token should not reach that far.

## Decision

The route is `Requirement::StepUp(admin:users:write)`: only a browser session of an account with
the permission that confirmed its password (and second factor) in the last five minutes may ask.
An API token is refused with 403 whatever its scopes, like on every step-up route; a session whose
step-up is stale gets 403 `step-up-required`. The rest stays as it was: an admin account gets no
reset link through the API (only `stuffcloud-app reset-link <login>` on the host), a service
account none at all, and the operator's host command is not affected. The permissions document
(`docs/api/permissions.md`) and the matrix test of `authz.rs` state it.

## Consequences

- Positive: a stolen token cannot turn into a person's session; the audit row of the issue names
  the session (`user:<id>/session`, ADR 0023 addendum).
- Negative: automation cannot issue reset links through the API any more; an operator does it on
  the host, or an admin in the browser. Admins in a stale session confirm their password first.

## Open points

None.

## Alternatives considered

- **Keep the route open to tokens with a short expiry**: the link outlives the token's expiry, so
  the bound does not hold. Rejected.
- **Refuse tokens by a rule on this route only, without `StepUp`**: the matrix would need a second
  kind of requirement for one route; `StepUp` already means "a session, never a token". Rejected.

## Links

- [ADR 0020](0020-second-factor-and-step-up.md) decision 10, [ADR 0005](0005-auth-model.md),
  [ADR 0023](0023-api-tokens.md) addendum (#299), `docs/api/permissions.md`.

## Addendum: a token reaches only its own subtree, the issuer as it is now, the reset actor, invitations by token (#317, 2026-12-19)

An independent verification of #299 found that the cascade of the ADR 0023 addendum could be
escaped, and a race and two nits around it. This addendum fills those gaps; it changes no decision
above or of ADR 0023.

1. **A token changes or rotates only itself and the tokens it made.** The grant check asked only
   whether the target lies within the acting token (scopes a subset, expiry no later). A token
   with `tokens:write` could therefore rotate any token of its account that lies within it, and
   its own parent when both have the same scopes and expiry, receive the new secret and keep a
   token that revoking or rotating the acting token never reached; through `PUT` it could change
   (even widen, up to its own rights) a token it did not make. The same held for a token with
   `admin:tokens:write` and the tokens of service accounts. Now, when an API token sends a `PUT` of
   an existing token or a rotation, the target must be the token itself or one of its
   descendants (made by it directly or through others, the recursive query of the cascade);
   otherwise 403 `forbidden`, "a token changes or rotates only itself and the tokens it made",
   and nothing changes. It holds for the person routes and the admin routes alike, and it is
   checked in the write's transaction. A create is not affected (the new token records the
   acting token as its issuer), nor is a revocation (it only takes away). A browser session and
   the operator on the host are not bound by it: they are the roots that tokens descend from.
   Tokens are never re-parented, so the tree stays free of cycles.
2. **The issuer as it is now.** The request carries the hash of the secret it authenticated with.
   The immediate transaction of every create, change and rotation by a token selects the acting
   token by id and that hash, and only while it has not expired; when it is gone (revoked,
   rotated or expired while the request ran) the answer is 401 and nothing is written. The write
   must also lie within the acting token's row as it is then (`within_issuer`): a token narrowed
   while its request ran grants nothing beyond what it holds now (403), and a token rotates
   only descendants that still lie within it.
3. **The reset link's audit row names the request's actor** (`user:<id>/session` today, because
   the route needs a stepped-up session), passed from the request instead of being rebuilt as a
   session in the store, so the row stays right if the requirement ever changes.
4. **Invitations by token are accepted.** `POST /api/v1/admin/invitations` stays
   `admin:users:write` without step-up, so a token with that scope (an admin's, limited in time)
   can create an invitation, and whoever redeems it holds a lasting interactive account. That is
   accepted: the account it creates has the role `user` only, never more (an admin is made by an
   admin's later role change, which needs its own permission); it is a new account, not a
   person's existing one, so it cannot take over anyone (unlike a reset link, the reason for the
   decision above); the invitation can be revoked until it is redeemed; and the row of its
   creation names the token (`user:<id>/token:<id>`), so the admin who finds a leaked token sees
   what it invited. Requiring step-up would make inviting automation impossible for no gain over
   these bounds.

The tests: `crates/db/src/tokens_tests.rs` (subtree, issuer gone and narrowed, a property test
that no token rotates or changes a token outside its subtree), `crates/app/src/tokens_tests.rs`,
`crates/app/tests/integration/tokens.rs` (person and admin routes) and the regression entry in
`crates/core/tests/regression.rs`.

## Addendum: the owner's role as it is now, a lower role narrows the tree, invitations go with their token (#320, 2026-12-19)

The security review of #317 found the last path by which a token became a person's session (the
`smtp` settings group; decided in [ADR 0026](0026-step-up-for-mail-and-sign-up-settings.md)) and
two gaps around this record's cascade. This addendum fills them; it changes no decision above or
of ADR 0023.

1. **What a token may grant is its scopes within its owner's role now.** The issuer of a request
   (`Grantor::of`) takes the owner's role when the request is authenticated, and the store
   checked the acting token's stored scopes only. A role lowered while the request ran therefore
   still let the token grant, change to or rotate a token with a scope the role no longer has.
   The write's transaction now reads the acting token's row with its owner's role in the same
   query and bounds the write by the token's effective scopes (its scopes within that role,
   `stuffcloud_core::policy::effective`); beyond them the answer is 403 and nothing changes, as
   for a token narrowed meanwhile (decision 2 of the #317 addendum). Narrowing a token with a
   `PUT` revokes the children beyond its new scopes within its owner's role in the same way.
2. **A lower role narrows every token of the account at once.** Lowering the role of a service
   account (`PUT /api/v1/admin/service-accounts/{login}`) or of a person (`set_role`) revokes, in
   the same transaction, every token that a token of the account made beyond what that token may
   do under the new role, with everything it made, also tokens of other accounts (a token with
   `admin:tokens:write` makes tokens for service accounts); each revocation is audited as
   `token.revoked` by the actor of the change. The account's own tokens are not changed: their
   stored scopes stay and the role bounds them at every request, so raising the role again gives
   them back; what they made beyond the lower role does not come back. A higher role revokes
   nothing. After the change every live token lies within what its issuer may do now.
3. **A revoked or rotated token takes its unredeemed invitations along.** Revoking a token (with
   its descendants), rotating it (with its descendants), revoking every token of an account,
   deleting a service account, redeeming a password reset, logging out everywhere with the
   tokens, and the cascades of decisions 2 and of the ADR 0023 addendum revoke the invitations
   that one of the revoked or rotated tokens created and nobody has redeemed, each audited as
   `invitation.revoked` by the actor of the revocation. The token that created an invitation is
   the actor of its `invitation.created` audit row (`user:<id>/token:<id>`), written in the
   transaction that stores the invitation and never purged, so no migration is needed. An
   invitation that a session created, and one whose token merely expired, stays: an expiry is
   not a sign of a leak. Decision 4 of the #317 addendum (invitations by token are accepted)
   stays; this bounds what such an invitation outlives.

The tests: `crates/db/src/tokens_tests.rs` (a role lowered behind a request, the cascade of a
lower role for a service account and a person, a property test that after any lower role
exactly the tokens on a chain with a token beyond its issuer's effective scopes are gone, the
invitations of revoked, rotated and cascaded tokens) and the regression entries in
`crates/core/tests/regression.rs`.
