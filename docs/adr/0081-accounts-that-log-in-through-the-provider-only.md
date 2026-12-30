# ADR 0081: Accounts that log in through the provider only

- Status: Accepted
- Date: 2026-12-30
- Decided in: issue [#526](https://github.com/Mozra-the-great/stuffcloud/issues/526). The owner decided that such a restriction exists and that an admin sets it. Everything else here is a proposal of the pull request
- Closes the point that [ADR 0043](0043-oidc-login.md) leaves open for people who leave, and says what holds for [ADR 0077](0077-a-second-factor-that-the-instance-asks-for.md), decision 8, and
  [ADR 0080](0080-a-deadline-for-the-second-factor.md), decision 11. Builds on [ADR 0033](0033-account-administration.md) (the last usable admin) and [ADR 0046](0046-waking-tokens-is-widening-them.md) (tokens that work again)

## Context

- Whoever is locked at the provider still gets in here: with a password, a passkey, an open session or an API token. The provider tells the app nothing between two logins. The only answer was a list of things to do by hand ([docs/OIDC.md](../OIDC.md)), and it has to be done for each person, at the right moment.
- There are many ways in (password, second step, passkey, reset link by mail, from an admin and from the host, provider) and many ways to get another one (set a password, add a passkey or an app). The next one will be written by somebody who does not think of this rule.
- A restricted account can lose its only way in: the provider is down for an afternoon, gets another issuer, or is removed from the settings. If the admins are restricted too, nobody could repair it.

## Decision

1. **The restriction belongs to the account.** `PUT /api/v1/admin/users/{login}/sign-in` with `{"provider_only": true}`, `stuffcloud-app user sign-in <login> provider-only` on the host, and "Provider only" in the list of accounts of the admin area. It is a resource of its own and no field of the account: a script that writes role and state must not lift it by leaving a field out.
   A session of an admin who confirmed it a moment ago sets it, never a token, and never for the own account.
2. **What the account had is removed, not switched off**: password, passkeys, authenticator app (also one that is being set up), recovery codes, open second steps and the reset link. All sessions end. The dry run and the answer name all of it (`removed`, `ended_sessions`).
   - Something that is switched off is a second state that every way in has to ask for, and that comes back with one click: a password from years ago that nobody has thought of since, on an account that perhaps was restricted because it was known to somebody.
   - The price is that a mistake cannot be undone. The page says so before, and the way back is a reset link.
   - **Invitations stay.** They belong to whoever is invited and open no account that exists.
   - **Links with the provider stay**, also those with an earlier issuer. They are what the account is for, and [the list](../OIDC.md#accounts) shows them.
3. **Lifting it gives nothing back.** The person goes on logging in through the provider, and can set up other ways again; without the provider an admin gives a reset link (for admins and former admins the host does, ADR 0037). All sessions end. **API tokens that waited at that moment (decision 5) are revoked**, with the tokens they made, and the answer names them:
   otherwise lifting would wake tokens that nobody has logged in for, perhaps of somebody who left. Tokens that did not wait go on, and nothing ends them any more but their own end: the answer and the dry run say how many (`continuing_tokens`), and the page asks to revoke them when the person has left.
4. **One rule in the database, not a check in each way in.** Triggers refuse to store a password, an app, a passkey or a reset link for a restricted account, and a session that did not begin at the provider. So it holds in the transaction of whoever writes, whatever was checked before, and for ways in that do not exist yet. The API answers `409 provider-only`.
   - A test takes every way in and every way to set one up, lets it check everything it checks, restricts the account in that moment, and lets it write.
   - The confirmation before something important (step-up) goes through the provider, which exists since ADR 0043. By password and by passkey it is refused.
   - A mail with a reset link is not sent, and the answer to the stranger who asked is the same as ever.
5. **For how long the account can be used after its last login at the provider**: `access_days` in the settings group `provider-only`, 1 to 90, **7 by default**. After that its sessions are over (`401`, as when they time out), and its API tokens wait: `403 provider-login-required`, on every route that is not public. The next login through the provider wakes the tokens. Nothing is revoked, so automation survives a holiday.
   - **It is decided at each request from what is stored**, and once more inside each write. No job has to run for it.
   - As "last login" counts what the provider vouched for with a login by the person: a login, a confirmation, a link. The use of a session or a token does not count.
   - **The app cannot see whether the person did anything for a login.** While a session at the provider is open, a login can pass there without a question, and it extends the time here like any other. So the days count from the moment when the provider lets the person in no more, and for that it has to end its own sessions too when it locks somebody.
     Asking for a fresh proof at every login (`prompt=login`) would make everybody pay for it, and would not help against a provider that goes on vouching for somebody.
   - **A login after the end ends the older sessions first.** Otherwise a session that somebody else holds, and that was over, would work again with it.
   - 7 days are the longest life of a session, so nobody notices the limit who works in the browser. Whoever has tokens logs in once a week. The price is that somebody who left can go on for up to 7 days: whoever must be out at once is disabled (as before). A shorter time is one number away.
   - **A provider that is down for a while** therefore disturbs nobody who logged in lately. Whoever has to log in on that day waits, or an admin lifts the restriction.
   - Another number counts at once for everybody, in both directions. A larger one can wake a token, or a session that nobody has looked at since. The group is written with a confirmation, never by a token.
   - **Service accounts are not concerned**: nobody logs in to them. They are the right owner for automation that must not depend on a person. Whoever leaves may have seen their tokens, so [the list](../OIDC.md#when-somebody-leaves) still has them.
   - **Hosted sites and edit links are not concerned**: they are no login to the account (ADR 0077, decision 10). Disabling the account takes them offline.
6. **The time is that of the wall clock**, not the running clock of [ADR 0080](0080-a-deadline-for-the-second-factor.md). There, an error locks everybody out and time must not pass while nobody could act. Here, time must pass while the app is off: whoever was locked at the provider a month ago is not to get in because the server was switched off meanwhile. And an error costs one login at the provider, which puts it right.
   - A clock that is ahead ends access too early; the next login repairs it. A clock that was ahead during a login leaves a time in the future: that counts as no login (with a minute of tolerance), so it opens nothing for years.
   - **Such a login is forgotten for good**, not only passed over while it lies in the future: when its time comes it would count after all, for `access_days`, for somebody who is perhaps locked at the provider since. The first request with a session or a token of a restricted account forgets it, and for all accounts, the restricted ones or not, the start of the app and the cleaning every ten minutes.
     That includes times that the migration took over. Only an app that does not run from the correction of the clock until that time comes cannot tell such a login from a real one.
   - The price: a clock that is behind for a moment, by more than the minute, makes real logins look as if they lay in the future, and they are forgotten too. That costs each restricted account one login at the provider.
   - A clock that is behind by days gives those days, as it does to every session. A restored backup brings back the last login it knows.
   - An account whose last login is not known (it was linked before this version and never came back) has no access until it logs in. The migration takes over the time of the last login that the links have.
7. **A second factor** is the business of the provider for a restricted account, because it has no password (ADR 0077, decision 8). So the restriction is a way out of the demand. It is not an unnoticed one: only an admin takes it, never for the own account; the answer and the dry run say it (`second_factor_left_to_provider`), the page asks before, and the settings of the demand count these accounts (`without_password`).
   Restricting an account that is locked for lack of a factor (ADR 0080) ends the lock for the same reason. When the restriction is lifted and the account gets a password, it is asked again, and its count goes on with what was left. Only when nothing was asked of it for as long as the whole time it gets that anew, like every account (ADR 0080, decision 5).
   - The alternative, a factor here after the login at the provider, would make the person confirm twice and would need ways in that this restriction removes.
8. **An admin with a password always stays.** Restricting an admin is refused (`last-admin`) while no other person is an active admin with a password. The question and the write are in one immediate transaction, so of two admins who are restricted at the same moment one stays. That also holds for an admin who has no password already.
   A restricted admin does not count as usable in any other rule either, because it has none: roles from the provider can take and give theirs freely, and never the one of the last admin with a password. The way on the host is `user sign-in <login> any`, then `reset-link <login>`; both need no login.
9. **Without a link there is no restriction**: `409 no-linked-provider` when the account is not linked with the provider that the settings name now. The last link of a restricted account cannot be removed, by nobody; the rule that a login has to be left (ADR 0043) does that without a change, because there is nothing else.
10. **The provider is switched off, gets another issuer, or is removed.** That is allowed, and the dry run says for how many accounts nothing else is left (`lost_logins`, ADR 0054). Restricted accounts stay restricted: nothing opens by itself. Nobody logs in to them, open sessions and tokens run to the end of decision 5, and nobody can restrict further ones. With the same issuer again everything works as before. Otherwise an admin lifts the restriction and gives a reset link.
11. **New accounts** can begin restricted: `new_accounts` in the same group, off by default. It holds for accounts that a first login through the provider makes, and is small, because such an account has nothing to remove. It changes no account that exists. It is off because an update must not change what new accounts can do.
12. **Who is told.** The person gets a mail about the restriction and its end, like about every change of the ways in (ADR 0040). The account page says that the account is restricted and until when it can be used, and offers nothing that would be refused. An API token that waits says what it waits for. The audit log has `user.restricted_to_provider`, `user.provider_restriction_lifted` and `session.ended_by_provider_only`.

## Consequences

- Somebody who is locked at the provider, and whose sessions there have ended, is out here after `access_days` without anybody doing something here. What they made for others goes on until its own end: invitations, and reset links for others. Disabling the account remains the way for today.
- Whoever has a restricted account and tokens has to log in regularly. A token that is used by a machine alone belongs to a service account.
- When the provider is lost for good, each restricted account needs an admin. The dry run of the settings says how many there are.
- Each request of a session or a token reads one more row by its key, and the settings group only for a restricted account.

## Alternatives

- **Ask the provider regularly** (refresh tokens, back-channel logout, introspection): it would end access within minutes, and needs a secret for each person, a job, and a provider that supports it. It can be added later: what it would say goes into the same column.
- **Revoke the tokens at the end** instead of letting them wait: a holiday of eight days would break every script of the person.
- **Bind the restriction to the settings** (everybody or nobody): the admin who has to stay reachable without the provider would be an exception to it, and one instance often has people of both kinds.
- **A calendar date for the end in the account**: a job or each change of the setting would have to rewrite it.

## Links

- [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [OIDC.md](../OIDC.md), [auth.md](../security/auth.md), [ACCOUNT-DATA.md](../ACCOUNT-DATA.md)
- ADR [0040](0040-notices-of-sign-in-changes.md), [0043](0043-oidc-login.md), [0054](0054-links-and-lost-logins.md), [0077](0077-a-second-factor-that-the-instance-asks-for.md), [0080](0080-a-deadline-for-the-second-factor.md)
