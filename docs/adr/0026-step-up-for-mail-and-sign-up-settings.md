# ADR 0026: Step-up for the mail and sign-up settings

- Status: Accepted
- Date: 2026-12-19
- Decided in: issue [#320](https://github.com/Mozra-the-great/stuffcloud/issues/320) (security
  review of #317 and #299), [SPEC 6](../SPEC.md#6-users-roles-and-authentication),
  [SPEC 10.2](../SPEC.md#102-resources-and-write-semantics)
- Supersedes: decision 1 of [ADR 0015](0015-optional-mailer.md) in part (who may change the `smtp`
  settings group: `admin:settings:write` alone) and the reasoning of its first "Negative"
  consequence ("that role can already issue reset links for every non-admin account, so it is no
  escalation"). The rest of ADR 0015 stays. It applies the goal of
  [ADR 0025](0025-step-up-for-admin-reset-links.md) (a stolen token never becomes a person's
  session) to the two settings groups that still reached it.

## Context

ADR 0015 let `admin:settings:write` change the `smtp` group, on the ground that the same role
could issue a reset link for any non-admin account anyway. Since ADR 0025 that role can do so
only from a browser session that just proved its password, never with an API token. A token
with `admin:settings:write` (an admin's, limited in time) could still point `host` at a server
of its own (`security: none`, no login), call the public `POST /api/v1/auth/password-reset/request`
for a person with an e-mail address and without a second factor, read the link on its server,
set a password and keep a lasting interactive session that revoking the token does not end. The
mailer reads the group live, so the change works at the next request.

The `signup` group has a milder form of the same effect: a token could switch it to `open`, and
anyone could then register a lasting account of the role `user` (the effect of the invitations
that ADR 0025's addendum accepted, but without a single-use invitation to revoke).

## Decision

1. `PUT` and `DELETE` of `/api/v1/settings/smtp` and of `/api/v1/settings/signup` are
   `Requirement::StepUp(admin:settings:write)`: only a browser session of an account with the
   permission that confirmed its password (and second factor) in the last five minutes may
   write them; an API token is refused with 403 `forbidden` whatever its scopes, a stale session
   gets 403 `step-up-required`. A dry run is a write and needs the same.
2. **Every write, not only the delivery fields.** The rule does not look at which fields change
   (`host`, `port`, `security`, `username`, `from` decide where mail goes; `from_name` and the
   password reference are not harmless either: the reference names which secret of the
   deployment the app sends to the host). One requirement per route keeps it in the central
   table (A-07), in the permissions document and in the matrix test, with no rule inside a
   handler that could drift. `DELETE` is included for the same reason, and because a removal
   followed by a fresh `PUT` is a change in two steps.
3. Reading stays as it was: `GET /api/v1/settings/smtp` is `admin:settings:read` (a token may
   read it; it holds a reference, never a secret), `GET /api/v1/settings/signup` is public.
4. The other settings groups (`reserved-names`, `appearance`, `tokens`) stay
   `admin:settings:write`: none of them turns a token into a session or an account. The `tokens`
   group bounds tokens that a session makes; a token's own children never outlive it whatever
   the maximum says.
5. The host is not affected: the bootstrap file writes both groups at the first start (the
   operator's file, SPEC 10.7), and a host command for the groups comes with the `stuffcloud`
   client (H-13, #57), with the operator's rights.

## Consequences

- Positive: no API token reaches a person's session or a new lasting account through the
  settings any more; the routes say it in `docs/api/permissions.md` (`with step-up`), and the
  matrix test of `authz.rs` checks every caller against them.
- Negative: automation cannot change the mail server or the sign-up mode through the API; an
  admin does it in the browser (confirming the password when the session is older than five
  minutes) or the operator through the bootstrap file. Declarative `plan`/`apply` (SPEC 10.6)
  will run these two groups from a session, not from a token.
- Negative (unchanged from ADR 0015): a session with the permission can still aim `host` at any
  address and lets the app log in there with the operator's SMTP secret; the step-up makes that
  a deliberate act of a person, not of a leaked token. Pinning the host stays a follow-up (#152).

## Open points

None.

## Alternatives considered

- **Step-up only when `host`, `port`, `security`, `username` or `from` change**: the handler
  would compare the old and the new document and decide the requirement itself, against A-07's
  rule that a handler never authorises itself, and a token could still remove the group or
  change the rest. Rejected for the simple rule.
- **Pin the host outside the settings** (deployment configuration only): the one setting that
  could not be managed through the API (ADR 0010 decision 1); it stays an option for operators
  with #152's re-entry rule. Rejected as the fix of #320.
- **List the `signup` group as accepted** (like invitations by token): unlike an invitation, an
  open sign-up mode has no single-use record to revoke and lets any number of accounts in.
  Rejected.

## Links

- [ADR 0015](0015-optional-mailer.md), [ADR 0020](0020-second-factor-and-step-up.md) (step-up),
  [ADR 0025](0025-step-up-for-admin-reset-links.md) and its addenda (#317, #320),
  `docs/api/permissions.md`, `crates/app/src/server.rs` (`table`),
  `crates/app/tests/integration/authz.rs`, `crates/app/tests/integration/mail.rs`
  (`a_token_cannot_redirect_reset_mail`).
