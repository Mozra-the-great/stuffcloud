# ADR 0080: A deadline for setting up the second factor

- Status: Accepted
- Date: 2026-12-30
- Decided in: issue [#566](https://github.com/Mozra-the-great/stuffcloud/issues/566). The owner decided that there is a deadline of 30 days by default, that admins can change it, that the account is
  locked afterwards until an admin releases it, and that a release gives the same time anew. Everything else here is a proposal of the pull request
- Closes the open point "a deadline" of [ADR 0077](0077-a-second-factor-that-the-instance-asks-for.md) and limits its rule that such an account can always set up a factor and delete itself: that holds until the deadline.
  Builds on [ADR 0033](0033-account-administration.md) and on the clock of [ADR 0056](0056-the-life-of-a-site.md)

## Context

- An account that lacks the factor the instance asks for gets a session that can only set one up (ADR 0077). That lasts for ever: whoever learns the password of an account that nobody uses any more can set up a factor of their own and has the account.
- An account begins and stops to lack a factor in many ways: the setting, a role (from an admin, the host or the provider), a factor taken off by its owner or by `2fa-reset`, a password for an account that had none. The next way will be written by somebody who does not think of this one.
- Clocks are wrong: a device without a battery clock starts in the past, one can be years ahead for a while, a backup brings back an old state. An error in the count of a site takes a site offline. An error here locks out everybody at once, the admins too.

## Decision

1. **The setting.** The group `second-factor` has `deadline_days`: 1 to 365, 30 by default. Less than a day would lock people before they have read the mail, and more than a year is no deadline. There is no value for "never": who wants that asks nobody for a factor. A document stored before this version counts as 30 days.
   A write needs the field, as every full document does.
2. **Time counts only while `app` runs.** The count of an account is measured with a clock of its own (`factor_clock_*`), which goes forward by the time between two looks, an hour at most, and never backwards. So a clock that is years ahead, behind, or put right after the start costs nobody more than an hour for each wrong reading, and
   a restored backup goes on where it was. It is also the right measure: while `app` is off, nobody can set up a factor, and nobody who has only the password can do it for them.
   - **No time passes while nobody can set up a factor at all** (a secrets key that cannot be used, at an address without passkeys; ADR 0077, decision 9).
   - A calendar date would be simpler to say. It would lock everybody at the first look after a clock that is a year ahead, and undoing that needs the rules of [ADR 0078](0078-sites-without-the-right-to-host.md), decisions 6 and 7, for something with worse results.
3. **Who lacks a factor is compared, not announced.** A pass each minute compares the table `factor_times` with the accounts, and begins, stops and continues the counts. No write has to say anything. Whether the time is over is not stored: it is a part of the query of each session and token, and each write asks again in its transaction.
   So it counts for sessions that exist, without a job that ends them. If no pass can write (a full disk), the clock stands and nobody is locked who was not before.
4. **When the time begins.** With the first pass that finds the account without the factor it needs, so within a minute:

   | What happens | The time |
   |---|---|
   | The update to this version, with the setting on | begins for everybody without a factor; nobody is locked by the update |
   | The setting is turned on or reaches more roles | begins for whoever is asked now, or goes on with the rest (decision 5) |
   | A new account, or a role that is asked | begins, or goes on with the rest |
   | The last factor is taken off, by the owner or by `2fa-reset` | begins, or goes on with the rest |
   | A factor, another role, the setting off | stops |
   | The account is disabled | stands still, and that never gives new time (decision 5) |
   | An admin releases the account | begins anew |

5. **The time is used up once.** When it stops, what was used stays used, and it goes on with the rest. An account that lacked nothing for as long as the whole time gets it anew. A disabled account that lacks its factor is not one of these, however long it is disabled: its rest stays, and an account whose time was over is locked again once it is enabled. So setting up a factor and removing it again extends nothing, and neither does the setting off and on. Consequences:
   - Turning the setting off lets everybody in at once. Turned on again within that time, it locks those again who were locked before. The answer to the write and the dry run says how many (`factor_demand.locked`), and the admin page says it before saving.
   - Who removes the last factor after having used up the time is locked at once. The page says so before.
   - `2fa-reset` does not give new time by itself, because it would be a way around the deadline that nobody notices. It says so, and `user release` does it.
6. **Another length.** A longer one counts for everybody whose time is not over. A shorter one counts only for times that begin later: nobody gets less than they were told. What is over stays over until a release.
7. **After the end** the account is locked:
   - **A login with the right password answers `403 second-factor-overdue`** and starts no session. So does a login through the provider to an account that has a password here, after the provider said who it is. The role that the provider says is set before that, because it decides whether a factor is asked for, and it stays when the login is refused: a demotion must not wait for a factor. With a wrong password the answer is the one for an account that does not exist. The attempt does not count as a success, so it does not
     clear the count of wrong passwords. It is audited (`login.second_factor_overdue`, once a minute for an account) and counted.
   - **A session from before can only log out**, here or everywhere, without the options that also revoke tokens and end edit links: those need an account that proved more than its password. `GET /auth/session` is public and says `second_factor_overdue`, so the web page can explain it.
   - **It cannot delete itself.** Before the end it can (ADR 0077). Afterwards the password proves too little: the reason for the deadline is that somebody else may know it by then. An admin can delete the account.
   - **An API token** gets the same answer as before the end. It could do nothing then either, and it need not learn more.
   - **A passkey** is a factor, so an account that has one never gets here.
   - **A new password from a reset link** can be set, and unlocks nothing: it proves the mailbox, not a second factor.
   - **Sites stay online and edit links go on working.** They are no login (ADR 0077, decision 10), and visitors have nothing to do with the deadline. An admin who wants them offline disables the account.
8. **A release** (`POST /api/v1/admin/users/{login}/second-factor/release`, `stuffcloud-app user release <login>`, the list of accounts in the admin area) forgets the count, so the next pass begins it anew with the length that holds then. It works before the end too, can be repeated without harm and has a dry run. It needs a session of an admin who confirmed it a moment ago,
   never a token, and it is not possible for the own account. It is audited (`user.second_factor_released`).
   - **The sessions of a locked account end with it** (`session.ended_by_release`, `ended_sessions` in the answer). They could only log out, so nobody loses anything, and otherwise whoever holds one could set up a factor with it. Before the end sessions stay: somebody may be setting up a factor in one.
   - **Until the factor is there the password alone is enough again to set one up.** When somebody else may know it, the order is: a reset link, wait until the new password is set, then the release. The old password works until the link is used. For admins and former admins the link comes from `stuffcloud-app reset-link` on the host (ADR 0037). The page says so.
9. **Nobody locks the instance out.** An admin whose time is over is not locked while no other usable admin (a person, active, with a password; ADR 0033) is in time or has a factor. That is a part of the same query, not a state, so two admins whose time ends in the same moment both stay open, and each is locked as soon as the other has a factor. They can still do nothing but set one up. On the host,
   `user release`, `settings put second-factor` and `settings delete second-factor` work without any login.
10. **Who is told.** `GET /account/second-factor` says until when there is time (`set_up_until`), and the page shows it, also before the last factor is turned off. When 7 days are left, or half of the time if that is less, one mail goes out for each count, in German and English and without a link: a mail that asks to log in through a link is what phishing looks like. It waits in the database, so a
    mailer that is set up later still reminds. A wait for the next attempt that is longer than any there is comes from a clock that was ahead, and is ignored. The list of accounts says who lacks a factor, until when, and who is locked.
11. **Accounts without a password stay out**, as in ADR 0077, decision 8 (#526).

## Consequences

- With the setting on, a password that is found after the deadline is worth nothing for an account that was never secured.
- An instance that is switched off every night gives more than 30 calendar days. The date shown is the earliest one, and it moves by the time the app was off.
- The count is right to about a minute: a factor that was there for less than that between two passes is not seen.
- A backup that is restored brings its counts back: a release after the backup is lost, and an account that was locked since then has its rest again.
- The exception of decision 9 leaves one gap: an instance whose admins all let their time pass has admins whose password alone still sets up a factor. An instance that nobody can manage would be worse. Whoever knows the password of one of them can set up a factor there, and at that moment the other admins whose time is over are locked. The way back is the host: `2fa-reset` and `reset-link` for the account that was taken, `user release` for the others. The audit log says for each when the time was over; that row is written for an admin of this exception too, who is not locked.
- The query of each request has one more lookup by key for accounts that lack a factor, and one over the admins for an admin whose time is over. A test fixes the plan.

## Open points

- The list of accounts has no filter for those who lack a factor or are locked.

## Alternatives considered

- **A date for each account, written when the count begins**: see decision 2.
- **A job that disables the account at the end**: it would be the same state as an account an admin disabled, sites would go offline, and enabling it would have to give new time.
- **End the sessions at the end**: a job, or a write in the query of a request, for something the query decides anyway.
- **New time with each new lack**: removing and setting up a factor once a month would keep the state open for ever.
- **Say it before the password is checked**: a stranger could ask which accounts exist and which of them are unprotected.

## Links

- [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [auth.md](../security/auth.md), [permissions.md](../api/permissions.md), [ACCOUNT-DATA.md](../ACCOUNT-DATA.md)
- ADR [0033](0033-account-administration.md), [0040](0040-notices-of-sign-in-changes.md), [0056](0056-the-life-of-a-site.md), [0077](0077-a-second-factor-that-the-instance-asks-for.md), [0078](0078-sites-without-the-right-to-host.md)
