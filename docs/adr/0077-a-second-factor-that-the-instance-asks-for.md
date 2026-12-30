# ADR 0077: A second factor that the instance asks for

- Status: Accepted
- Date: 2026-12-27
- Decided in: issue [#514](https://github.com/Mozra-the-great/stuffcloud/issues/514)
- Decides again, for accounts that have to have a second factor, what [ADR 0043](0043-oidc-login.md) (decision 15) left open. Builds on [ADR 0020](0020-second-factor-and-step-up.md) and [ADR 0031](0031-passkeys.md)

## Context

- A second factor is offered, not demanded. An operator who wants one for the admins, or for everybody, can only ask people.
- An account that has none has to be able to set one up, so it has to log in with less than what is demanded. What it can do in between is the size of the hole.
- A check that each route makes by itself is forgotten in the next route.
- Whoever turns the demand on can lock out people, and themselves.

## Decision

1. **A settings group `second-factor` with one field, `required_for`: `nobody` (the default), `administrators` or `everybody`.** `administrators` is the role `admin`, not moderators. Reading it needs `admin:settings:read`; every write needs a session with a step-up and never an API token,
   like `signup` (ADR 0026): a token could otherwise take away the rule that holds for its owner.
   A stored group that cannot be read asks everybody. A damaged row must not switch the rule off.
2. **An account lacks the factor when the setting names its role, it has a password, and that password alone would log in.** That is a person with neither an active authenticator app nor a passkey.
   - **A passkey counts without an app**, because the login with a password asks for it: an account with any passkey gets no session for the password, but a challenge (ADR 0031). A test does that with a real login. So the rule here and the rule of the login are the same one, and an account that the setting lets
     go on is never one that a stolen password opens.
   - **Recovery codes are no factor of their own.** A login with one is a login of an account with an app or a passkey, and goes on as usual. An account whose codes are used up still has its app or passkey and is asked for nothing; codes without an app or a passkey are worth nothing.
   - An app whose set-up was begun and not confirmed does not count.
3. **What such an account can do: read its own account, factors, passkeys and links to a provider; confirm itself (step-up) with the password or through the provider; set up an app or a passkey; log out, here or everywhere; delete itself.** Everything that needs an account is closed otherwise and
   answers `403` `second-factor-setup-required`. What is public stays public.
   - The list is short because **whoever knows only the password gets exactly this far.** Closed on purpose: the copy of the own data, the password, linking a provider, the list of sessions, the list of changes, new recovery codes. None of them is needed to set one up.
   - **A thief with only the password can delete the account, set up a factor of their own and lock the owner out. They can today as well**, with or without this setting: the password is the whole proof of an account without a factor, for its deletion too (ADR 0045). The setting does not make that worse, and it ends it as soon
     as the owner has a factor. Against a thief who is first there is what there was: every change of a factor ends the other sessions and is mailed to the owner when mail is set up (ADR 0040), and the host has `2fa-reset` and `reset-link`. Closing the deletion would keep people with an account that they can neither use nor leave.
4. **It is decided in one place.** A route declares its requirement as before. Whether it stays open is a second word in the same declaration (`while_setting_up`), so **a new route is closed until somebody says otherwise**. `policy::admit` decides, `docs/api/permissions.md` has it as a column, and a test compares the open routes with a list
   written by hand, and asks every route as every kind of caller in this state.
   - A refusal that a factor would not change (a missing role or scope) stays what it is. A missing step-up does not: it alone would not help.
5. **It counts at once, for everything that is logged in already.** Whether the account lacks the factor is a part of the query that finds the session or the token of a request, so there is no second read and no copy that could be old. Every transaction that writes asks again (`caller.rs`), so a request that runs while the
   setting is turned on, a role changes or a factor goes makes no change in its name after that, with the exception below. The setting, a new role, a removed factor and a reset need no end of a session.
   - What only reads and has begun, such as a copy of the own data, finishes.
   - **A file whose upload has begun still ends in the draft.** The place for it was reserved in a transaction that asked; when the bytes are there, the last step only replaces the reserved size by the real one (`settle_upload`) and does not ask, or the count of the files would be wrong. A draft is seen by nobody else, and to publish it is a write of its own that asks.
6. **The last factor can be removed**, with the step-up it always needed. The account is then where one is that never had any. A person changes a phone that way, and a refusal would keep factors that are lost. The web page says what follows before it does it. `2fa-reset` on the host leads to the same place.
7. **API tokens of such an account reach public routes only, and work again as soon as there is a factor.** They are not revoked: a backup that waits is easier to repair than one whose token is gone. A token sets nothing up. The text of the refusal does not tell a token that the account has no factor, only that its owner has to log in in a browser. **The type of the problem is the same for both, so that programs can tell this from a missing right, and whoever knows it can conclude it.** **Service accounts are not concerned**: nobody logs in to them.
8. **`acr` and `amr` of the provider are still not read, and an account that has no password here is left alone.** Its only ways in are a passkey, which is two factors, and the provider, who demands what it demands.
   - Providers name their methods differently, many send nothing, and `amr` says what the provider believes, not what it checked. A setting that seems to demand a factor and depends on such a word is worse than one that says where it ends. The admin page says that people who come through the provider need the demand there, and the
     answer to a write says how many there are (`without_password`).
   - **An account that has a password as well needs a factor here**, however it logged in this time: the password is a way in that the provider does not guard.
   - A login through the provider asks for no factor of this app, as before, even when the account has one (ADR 0043, decision 15).
9. **Nobody turns it on for the own account without having a factor**: `409` `own-second-factor-missing`, for a dry run too. So the last admin does not lock themselves out by a click. It is checked in the transaction that writes.
   - **Everybody else finds the set-up at the next request.** Each write and each dry run says how many accounts that is (`factor_demand.to_set_up`); disabled ones are counted, because they are held when they come back.
   - **The host and the first start have no account of their own, so they may.** `stuffcloud-app settings put second-factor` works with nobody who has a factor, and `settings delete second-factor` is the way out when something went wrong. A bootstrap file may contain the group: the instance starts, its first admin logs in with the password
     and gets to the set-up. A test does that. An API token never writes the group, so there is no third case.
   - **With a secrets key that is configured and cannot be used, nobody sets up an authenticator app** (`503`), and where the app address cannot have passkeys either, nobody can set up anything: everybody without a factor is held until that is repaired. The write does not warn about it. The way out is on the host: repair the key file and restart, or
     `settings delete second-factor`. The README says so.
10. **Visitors, hosted sites and edit links are not concerned.** They do not log in to an account. The sites of somebody who has to set up a factor stay online, and whoever has an edit link goes on writing (ADR 0069).
11. **A refusal is counted and audited like every other** (`access.denied`, rule `second_factor_missing`): at most one row a minute for each account, permission and rule, so an account that tries several areas leaves several rows. A write that was already running is limited for each account and rule.
12. **The web page leads there.** After the login, and wherever a page needs an account, it goes to `/account/second-factor`, says why, and returns afterwards to where the person wanted to go. When the demand begins while somebody works on a page, the page stays with everything typed in it, says that the server wants a factor first, and links to the set-up in a new tab; then the same button works.

## Consequences

- With `everybody`, a stolen password no longer opens an account that has set up its factor, and opens nothing but the set-up of one that has not.
- Until everybody has a factor, there are accounts that whoever knows the password can take over. The number is in the answer to every write of the group, so an operator sees when it is zero.
- Automation that uses a token of a person stops when the demand reaches that person. A service account is the right owner for it.
- The query of each request has three more index lookups, and one for the setting. A test fixes the plan.

## Open points

- A link that an admin gives out for the set-up would close the time in which the password alone sets up a factor. Not built: it needs somebody who hands the links out. The deadline that was open here is [ADR 0080](0080-a-deadline-for-the-second-factor.md): after it the account can neither set up a factor nor delete itself until an admin releases it.
- Whether the copy of the own data should stay open in this state. It is closed: whoever knows only the password would get everything in one file, and the owner has it again after the set-up.

## Alternatives considered

- **Refuse the login**: nobody could set up a factor without the operator.
- **Set up the factor before there is a session**: a second kind of half login, with its own CSRF, rotation and throttles. The session that can do little exists already.
- **A flag in the session**: it is old as soon as the setting, the role or a factor changes. It would have to be corrected in every place that changes one of them.
- **Check it in a middleware with a list of paths**: a list beside the declarations drifts away from them. The declaration and the matrix are one place already.
- **Keep the last factor**: see decision 6.
- **Trust `amr` when it is there**: see decision 8.

## Links

- [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [auth.md](../security/auth.md), [OIDC.md](../OIDC.md), [permissions.md](../api/permissions.md)
- ADR [0005](0005-auth-model.md), [0020](0020-second-factor-and-step-up.md), [0023](0023-api-tokens.md), [0026](0026-step-up-for-mail-and-sign-up-settings.md), [0031](0031-passkeys.md), [0040](0040-notices-of-sign-in-changes.md), [0043](0043-oidc-login.md), [0045](0045-export-and-deletion-of-an-account.md)
