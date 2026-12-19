# ADR 0025: Step-up for admin reset links

- Status: Accepted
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
