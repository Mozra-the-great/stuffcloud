# ADR 0035: The audit log can be read by an admin, and only its age removes a row

- Status: Partly superseded by [ADR 0039](0039-attempts-of-a-session.md) (a passkey whose counter goes back no
  longer has a row every time); the rest stays accepted
- Date: 2026-12-23
- Decided in: issue [#39](https://github.com/Mozra-the-great/stuffcloud/issues/39) (A-09),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [SPEC 16](../SPEC.md) decision 6 (12 months)
- Supersedes: in part the addendum for #320 of [ADR 0025](0025-step-up-for-admin-reset-links.md), "never purged"
  about the row of an invitation (decision 8). That a revoked token takes its invitations back stays.
- Follows [ADR 0005](0005-auth-model.md) (what is audited), [ADR 0010](0010-api-first-and-configuration-as-code.md)
  (API and command line first) and
  [ADR 0033](0033-account-administration.md)

## Context

The app has written an audit log from the start, but only somebody with a shell and SQLite could read it,
and no row ever went. The SPEC promises 12 months. Reading it is one more way to learn about people, and
removing rows is what somebody who broke in wants most, so both need rules.

## Decision

1. **One route reads, none writes**: `GET /api/v1/admin/audit`, and `stuffcloud-app audit list` on the host with
   the same filters and the same document. No route adds, changes or deletes a row.
2. **A permission of its own**, `admin:audit`, for admins. The log shows when everybody logs in, which the
   right to manage users does not include for a token; and a token for a log collector needs nothing else.
   Only `read` is used: `admin:audit:write` exists because every area has both levels, and gives nothing more.
   Tokens that exist do not get it.
3. **It shows what the row holds**: internal ids, fixed names, times, and the id the operator gave a secrets key. No login name is added: whoever may
   know it reads `GET /api/v1/admin/users`, whose `meta.id` is the id in the log. The filter `actor=user:7`
   covers the sessions and tokens of the account; `actor=none` is the operator on the host, the app itself, and a request
   nobody was signed in for (somebody asked for a reset link).
4. **The order is that of the row ids, newest first**, and a page continues after an id. Ids say what was written
   after what, also when the clock was set back, and rows that are added or purged between two pages move
   nothing. Filters compare whole values (no patterns) and are strict: an unknown or repeated parameter is a
   400, never a list that looks filtered.
5. **A request looks at 20,000 rows at most**, whatever the filters. The app has one connection, and `limit` only
   bounds what is returned: a filter that matches nothing would read the whole log, again and again for a token
   that asks. So a page can be short or empty and still have a `next`; only a missing `next` is the end. The
   command on the host goes on by itself until it finds something.
6. **A row is removed when it is older than the retention**, 365 days, by the periodic purge, at most 500 rows
   at a time with a pause in between, because the app has one connection.
7. **The retention is deployment configuration**, `STUFFCLOUD_AUDIT_RETENTION_DAYS` (90 to 3650), and no settings
   group: whoever holds an admin session could otherwise set it to a day and wait ten minutes.
8. **Rows about objects that still exist get no exception.** What the app itself needs to know is in the table of
   the object (who issued a token, when an account was disabled). The one exception is an invitation, whose
   row says which API token made it, so that revoking the token takes the invitation back (ADR 0025). It lives
   at most 30 days, so the shortest retention is 90; a test compares the two.
9. **The newest row always stays**, however old. Otherwise SQLite would give its id out again, and an instance
   nobody touched for a year would have an empty log.

## What somebody with an admin session can and cannot do

- **Cannot** remove, change or hide a row, shorten the retention or set the clock, not with a token either.
- **Can** add rows by acting. That pushes nothing out, because only age removes rows and there is no limit on
  their number. Most refusals are written at most once a minute per account and rule; a passkey whose counter
  goes back and the login of a service account are written every time.
- **Can** read who did what and when, by internal id, and look the ids up. Reading leaves no row.
- Whoever has a shell on the host, the database file or its backups can change everything. An operator who needs
  proof against that ships the log elsewhere, with a token that has only `admin:audit:read`.

## Consequences

Positive
- An admin can answer "who did this" without a shell; the promise of 12 months is kept.

Negative
- After the retention nobody can tell who created something that still exists.
- A server clock that jumps far ahead makes the whole log look old, and the next purge removes it, all but the
  newest row. That needs control of the host, or a broken time source; a backup is the way back.
  If the clock is then set back, an invitation can be valid again whose row is gone, and revoking the token that
  made it no longer takes it back; an admin can revoke the invitation itself.
- A clock that was behind has the same effect later: rows written in that time (dated 1970, for example) are older than any
  retention once the clock is right, and the next purge removes them, all but the newest row. A backup from before the purge
  has them (#399).
- A rare filter on a long log takes several requests.

## Alternatives considered

- **A settings group for the retention**: comfortable, and the first thing an intruder would change. Rejected.
- **`admin:users:read` for the log**: fewer names, but every token that lists accounts would see everybody's logins.
  Rejected.
- **Login names in the answer**: more personal data than the row has, for a log that is likely to be exported.
  Rejected.
- **Keep the rows of living objects**: the log would keep the history of an account for as long as it exists, which
  is not what 12 months promises. Rejected.
- **An index per filter**: helps the filter it was made for, not the combinations, and every login writes them all.
  Rejected.
- **A second connection with a time limit**: more parts, and an answer that depends on the load. Rejected.
- **Page numbers or an offset**: every new row moves the pages. Rejected.

## Links

- `crates/core/src/audit.rs`, `crates/core/src/list_query.rs`, `crates/db/src/audit_log.rs`,
  `crates/db/migrations/0015_audit_log_by_age.sql`, `crates/app/src/audit_api.rs`, `crates/app/src/cli_audit.rs`,
  `crates/app/src/maintenance.rs`, `crates/app/tests/integration/audit.rs`
