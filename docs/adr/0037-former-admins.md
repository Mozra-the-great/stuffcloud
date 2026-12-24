# ADR 0037: What an account keeps when it stops being an admin

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#388](https://github.com/Mozra-the-great/stuffcloud/issues/388), found by the security
  verification of [#363](https://github.com/Mozra-the-great/stuffcloud/pull/363)
- Supersedes: in part the addendum for #320 of [ADR 0025](0025-step-up-for-admin-reset-links.md), decision 2 (the
  own tokens of a demoted **person** no longer sleep until the next promotion), and decision 7 of
  [ADR 0033](0033-account-administration.md) (which links, tokens and invitations end with a role change)

## Context

No admin gets a reset link for the account of another admin (#147): a stolen admin session must not become a second
person. The rule looked at the role of the moment. Since ADR 0033 an admin can change roles, so the way round
was three requests long: set the other admin to `user`, issue the link and set a password, set the role back.
A link by mail had the same gap for whoever can also point the mail settings at their own server. Two things
outlived a demotion as well: invitations the admin had made, and the admin's API tokens, whose scopes slept and
woke with the next promotion.

## Decision

1. **An account that was an admin stays marked.** `users.admin_until` holds when it last stopped being one. While it
   is set, the account is treated like an admin's for reset links: none from an admin through the API (`403`,
   with a `detail` that says why), none by mail (the public answer stays the same), and a link that exists
   anyway is not redeemed. Only `stuffcloud-app reset-link <login>` on the host works.
2. **The mark has no end date.** Whoever can wait a day can wait a month, and the person may not look for as long.
   A promotion clears it, because then the role itself protects the account, and the next demotion sets it again.
3. **Only the operator takes it away**: `stuffcloud-app user allow-reset-links <login>`, audited as
   `user.reset_allowed`. There is no route, an exception to ADR 0010 with a reason: whoever wants the link would call
   it first. It is for somebody who was an admin long ago, and for a promotion by mistake.
4. **A promotion by mistake leaves the mark too**, however short it was. Whether somebody used the role in
   between is hard to tell, a rule about it would be one more thing to get round, and the cost is one command.
5. **The mark is a column, not a look at the audit log**, whose rows go after the retention ([ADR 0035](0035-audit-log.md)).
   The migration reads the log once, for accounts that were demoted before.
6. **Own tokens beyond the new role are revoked**, with everything they made, when a person's role changes. A
   demotion is often the answer to a leak, and disabling already ends tokens because nothing stolen may come back
   to life (ADR 0033); a sleeping `admin:*` scope would do just that. The whole token goes, not only the scope, as for
   the tokens it made (#320). Tokens within the role stay. A promotion revokes what an older version left asleep.
7. **The tokens of a service account still sleep** (ADR 0025). Its role is configuration that a tool sets and sets back,
   nobody logs in with it, and an account that leaked is deleted or has its tokens revoked.
8. **Invitations made as an admin are revoked** when the role goes, made with a session or with a token, for persons
   and service accounts: only an admin invites.

`GET /api/v1/admin/users/{login}` shows the mark as `meta.admin_until`.

## What a demoted admin's account allows

| | |
|---|---|
| the person | logs in with the old password, second factor and passkeys, with the lower role |
| another admin | changes the role, disables, revokes tokens; gets no reset link and no new password |
| a reset by mail | sends nothing |
| the operator | `reset-link` at any time; `user allow-reset-links` ends the mark |

An admin has no other way into somebody else's account: tokens of a person are never made or rotated by an admin
(only listed and revoked), and no route changes another person's password, address, passkeys or authenticator.

## Consequences

Positive
- Lowering a role opens nothing, now or later. It ends the account's sessions, its tokens beyond the new role with what they
  made, and its invitations.

Negative
- **Service accounts stay**, with their role and their tokens, also when the demoted admin made them in a session, and
  so does everything else an admin changed (settings, roles). They belong to the instance, and nothing but the audit log, whose
  rows end, says who made them. Whoever demotes or disables an admin because of a leak has to look at them: the answer of the
  API and of `stuffcloud-app user put`, a dry run too, names those with more than the role `user` in
  `service_accounts_to_check` (#399).
- A former admin who forgets the password needs somebody with a shell on the host, even years later.
- An admin can put this mark on any account by promoting and demoting it, which switches its reset by mail off. The audit
  log names who did it, and the operator can undo it.
- Two demotions leave no mark: one before the update whose audit row is gone (migration 0016 reads the log), and one by a
  process of the old version that still runs during the update. No release had a way to change a role, so this can
  only concern development builds. Promoting the account and demoting it again sets the mark.
- A demoted person's scripts stop when their token held one scope beyond the new role.

## Alternatives considered

- **Look for the role change in the audit log**: ends with the retention. Rejected.
- **A mark that ends after some days**: turns the attack into a slower one. Rejected.
- **Refuse to raise the role again after a reset**: the attacker already is the person then, with the data and the
  name, and any account could be raised instead. Rejected.
- **Let only the host demote an admin**: an admin could no longer react to a leaked admin account in the UI. Rejected.
- **Take only the scopes beyond the role from a token**: a leaked token stays valid, and its owner sees no change.
  Rejected.

## Links

- `crates/db/migrations/0016_former_admins.sql`, `crates/db/src/accounts.rs` (`operator_only`), `crates/db/src/auth.rs`
  (`change_role`), `crates/db/src/tokens.rs` (`revoke_own_beyond`), `crates/db/src/admin_accounts.rs`
  (`allow_reset_links`), `crates/app/tests/integration/users.rs`

## Addendum: which service accounts an answer names (2026-12-23, #414)

`service_accounts_to_check` left two kinds out:
- **A token that sleeps.** A service account that was an admin and is a `user` now keeps its tokens, and those with a scope
  beyond the role work again when somebody raises it. The answer names every service account with more than the role
  `user` **or** a live token with a scope beyond its role (or a scope this version does not know).
- **One made at the same moment.** The list was read before the change. It is read in its transaction now, so whatever
  was made before the change is in it, and whatever comes after it was made by somebody who still may.

It does not name a service account with the role `user` whose tokens lie within it, also when the admin who goes made it and
knows its secret. The audit log says who made a token, as long as the row is there.

`ended` counts the reset links that end too (`reset_links`): those for the account, when it becomes an admin or is disabled,
and those it made for others, when it stops being one or is disabled. Sign-in challenges end as well and are not
counted; they last five minutes and need the password.

## Addendum: a service account that is raised (2026-12-24, #39)

The answer to a change of a service account's role, a dry run too, names in `woken_tokens` the live tokens of the account
that may do more with the new role: the role before held back some of their scopes. Whoever raises an account sees which
old tokens work again, before the change. Nothing is revoked: the role is configuration, and the tokens belong to it.
