# `crates/db`

SQLite (rusqlite, WAL).

## Base (`migrations/`, `src/`)

- `migrations/`: the numbered SQL files
- `caller.rs`: `acting_as`: every write transaction checks the caller's session or token first; the one place that opens
  them
- `files.rs`: database files owner-only on Unix, `exposed_files` for the warning at `serve`
- `migrate.rs`: the runner of the migrations
- `store.rs`: resource store, its audit rows, bootstrap

## Accounts (`src/`)

- `account_data.rs`: `TABLES`: every column, what the export does with it, whose the row is; a new table or column is
  added there
- `account_deletion.rs`: deleting a person, cleaning the file afterwards; ADR 0045
- `account_limits.rs`: the limits of one account, `quotas_of`: what applies to it; ADR 0061
- `account_usage.rs`: what all accounts use, the most storage first; ADR 0062
- `accounts.rs`: passwords, registration, invitations, reset tokens, reset tokens for mail
- `admin_accounts.rs`: what an admin does with persons: list, role, disabling; the last usable admin stays;
  `is_disabled` guards every start of a session and every token write; ADR 0033
- `audit_log.rs`: pages of the audit log with filters, the purge by age
- `auth.rs`: users, hashed sessions, timeouts, rotation, session cap, security audit events
- `factor_times.rs`: compares who lacks a second factor with the rows, begins and stops the counts, releases, reminders;
  ADR 0080
- `identities.rs`: accounts of a provider: login, role from the groups, link, unlink, step-up; ADR 0043
- `passkeys.rs`: passkeys: counter, names, last way in; each write reads the passkey again
- `provider_only.rs`: accounts that log in through the provider only: what the restriction removes, for how long
  the last login there lasts; the triggers are in migration 0038; ADR 0081
- `required_factors.rs`: which accounts lack the second factor the instance asks for, asked with every session, token
  and write; ADR 0077
- `second_factor.rs`: TOTP credential with replay guard, per-code salted recovery codes, sign-in challenges, step-up
  mark, pending enrolment bound to a session and expiring, wrong-code count
- `sessions.rs`: the list of the sessions of a person, ending one or all; ADR 0075
- `sign_in_changes.rs`: what the owner is told about a changed way to log in or API token: written in the transaction of
  the change, limits per kind, due mails and their retries, accounts take turns; ADR 0040, ADR 0042
- `tokens.rs`: API tokens: hashed secrets, scopes, expiry, last use, rotation; service accounts

## Secrets (`src/`)

- `secrets.rs`: write-only secrets: ciphertexts only, written with their resource, versions in the ETag, rewrap
- `totp_secrets.rs`: TOTP secrets under the same keys through core's `SecretCipher`, plain without a key, rewrap,
  removing old plain text

## Hosting (`src/`)

- `app_addresses.rs`: the hold of former addresses of the app
- `blocklist.rs`: the blocklist, the sites whose files have to be read for it; ADR 0084
- `edit_links.rs`: the edit links of texts, hashed, and which text one opens; ADR 0069
- `held_names.rs`: the held names for an admin
- `hosting_periods.rs`: compares who may host with the rows of the sites, ends the seven days, the mails about it; ADR
  0078
- `routes.rs`: which route files there should be, hooks that notice writes to zones and sites; ADR 0050
- `site_conversions.rs`: a text that becomes files and back, in the transaction of the publish; ADR 0071
- `site_files.rs`: the room for uploads, lists of sites, files that have to go; ADR 0057
- `site_keys.rs`: sites without an account and the hash of the key of each, which site a key opens; ADR 0083
- `site_life.rs`: the states, ends and versions of sites, the files that have to go; ADR 0056
- `site_passwords.rs`: the hash of the password of a site, what `edge` is told, the marks of its file; ADR 0063
- `site_reads.rs`: which texts were read that could be read once, when their files go, which file of `edge` is ours; ADR
  0074
- `site_reports.rs`: the reports about sites as cases, what came of them, the block of a site and the appeal; ADR
  0082, ADR 0084
- `site_texts.rs`: which sites are texts, the version of one, which pages are old; ADR 0067
- `sites.rs`: names, visibility and holds of sites, names per account; ADR 0047
- `zones.rs`: zones and what a write would strand

## Tests

- `src/*_tests.rs`: the tests of the module of that name
- `tests/rebuild_memory.rs`: the rebuild after a deletion within a memory limit, #438
