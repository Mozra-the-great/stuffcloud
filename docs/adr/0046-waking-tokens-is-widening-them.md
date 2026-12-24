# ADR 0046: Waking the tokens of a service account counts as widening them

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#430](https://github.com/Mozra-the-great/stuffcloud/issues/430), found while verifying #414 and #415
- Supersedes in part [ADR 0023](0023-api-tokens.md) (decision 8: what a change of a service account asks of a session) and
  [ADR 0042](0042-notices-of-tokens-and-their-delivery.md) (decision 1: the kinds of notices; decision 2: a token that wakes others is told;
  decision 4: when a notice is marked)

## Context

- The tokens of a service account keep their scopes when its role goes down: they sleep ([ADR 0037](0037-former-admins.md)). A higher role
  wakes them. The answer names them (`woken_tokens`), but nobody was told, and `PUT /admin/service-accounts/{login}` asked for
  no step-up. So a copied session that could not make a token could still bring one back to life.
- A token an admin makes for a service account was told as "an API token", with the advice that a reset link revokes all tokens of the
  account. That token is none of the account's and stays.
- A notice was marked as taken before it had a place at the mail server. If it waited longer than the 20 minutes of an attempt, it was taken
  again.

## Decision

1. **`PUT /admin/service-accounts/{login}` is `Requirement::Issue(admin:users:write)`**: a browser session needs a fresh step-up, an API token
   passes with its scope, as for every write that makes or widens a token. It holds for the whole route: creating an account and
   lowering a role ask too, as every `PUT` of a token does. A rule for higher roles only would need the stored role before the request is let
   in, and authorisation is decided from the route alone (A-07). `DELETE` stays as it is: it only takes away.
2. **The host command stays as it is.** The operator has no session, and the command prints `woken_tokens`.
3. **Two more kinds of notices**, with limits of their own: `service_token_created` and `service_token_changed`. The mail and the account
   page say that the token belongs to a service account, that nothing done with the own account revokes it, and lead to the admin area.
4. **A role that wakes tokens is told** as `service_token_changed`, once for the change, to the person whose session gave it, **and to the person whose
   API token gave it**. ADR 0042 keeps quiet about tokens that make tokens because those lie within the first and are revoked with it.
   Neither is true for a token that wakes up. A role that wakes nothing is no news.
5. **A notice is marked when its attempt starts**, after it got its place. Until then it is due like any other; of several that wait with the
   same one, the first to start makes the attempt.
6. **What is given up is counted**: `stuffcloud_mail_deliveries_total{result="expired"}` and a log line, for a notice that could not be sent for
   an hour. An instance without mail counts none: nobody expects a mail there.
7. **An error is not an answer**: when the database cannot say what the address is, the notice is tried again on the schedule of
   a failed delivery. Only an account without an address ends it.

## What remains

- **An API token with `admin:users:write` can wake tokens that hold more than it does.** Whoever has it also needs the secret of a
  sleeping one to gain anything. The person behind it is told now. When the token belongs to a service account there is nobody to tell, and
  the audit log has the row. Refusing it would break setups that keep roles as code.
- The operator's changes on the host to a service account are in the audit log only.

## Consequences

- An admin confirms the password or a passkey before creating a service account or changing its role, if the last confirmation is older
  than five minutes. The page asks for it and goes on.
- Up to 36 mails an hour for an account instead of 30, still three of a kind.
- No migration: the kind of a notice is text in the database.

## Alternatives considered

- **A step-up only when tokens wake up**: needs the check in the handler, against A-07, and a dry run would have to answer differently from the write.
  Rejected.
- **`Requirement::StepUp`, as for the role of a person** (ADR 0033): no token could set a role any more, and service accounts are
  what configuration as code manages. Rejected.
- **Revoking sleeping tokens instead**, as for persons: ADR 0037 decided against it, for a tool that sets a role and sets it back. Rejected.
- **A longer time for an attempt**: moves the number and leaves the fault. Rejected.

## Links

- `crates/app/src/server.rs`, `crates/db/src/tokens.rs`, `crates/db/src/caller.rs`, `crates/db/src/sign_in_changes.rs`,
  `crates/core/src/sign_in_change.rs`, `crates/core/src/mail.rs`, `crates/app/src/mail.rs`, `web/apps/web/src/admin/pages/ServiceAccounts.svelte`
