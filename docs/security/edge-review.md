# Review checklist of `edge`

`edge` is the only process of stuffcloud that the internet can reach (SPEC 4, [ADR 0060](../adr/0060-the-edge-process-and-its-file.md)). Go through this list for every pull request that touches `crates/edge`,
`crates/edge-db`, `docker/edge` or a module of `crates/core` that they use. A box that cannot be ticked is a finding.

## What is in it

- [ ] No new dependency without a reason in `scripts/ci/check_edge_dependencies.py`. Never `stuffcloud-app` or `stuffcloud-db`.
- [ ] No outgoing connection, no process that is started, no file that is written, except empty ones into the directory of the marks ([ADR 0074](../adr/0074-a-text-that-can-be-read-once.md)), and reports into theirs ([ADR 0082](../adr/0082-reports-about-sites.md)).
- [ ] No new column in `crates/edge-db/src/schema.sql` that says something about an account, and none that `edge` does not need. A change of the schema raises `FORMAT`.

## What `app` writes for it

For every pull request that touches `crates/app/src/edge_file.rs`, `site_routes.rs`, `site_passwords.rs` or `crates/db/src/site_passwords.rs` ([ADR 0063](../adr/0063-the-password-of-a-site.md)).

- [ ] The lock is taken before the database is read, and one read gives the passwords and the routes.
- [ ] The file comes before the routes. A new step has its place in `protected_sites_tests.rs`, failing alone and as the last one.
- [ ] Whatever ends access (a new password, a site that goes, new keys) is answered with success only when the old file cannot count any more.
- [ ] No answer, audit row, export or log line has a password, a hash, a key or a mark.
- [ ] A write that changes whether a site has a password, or which, changes its `ETag` and its random version.

## Texts that can be read once

For every pull request that touches `crates/edge-db/src/marks.rs`, `crates/app/src/text_reads.rs`, `crates/db/src/site_reads.rs` or what `crates/core/src/caddy.rs` says about them ([ADR 0074](../adr/0074-a-text-that-can-be-read-once.md)).

- [ ] The mark is on the disk before the answer has the id. Whatever goes wrong before that leaves the text unread, whatever goes wrong after it leaves it read.
- [ ] The file is read once more after the mark, and only the same id that is still unread is named.
- [ ] A mark is made only for an id that is in the file, so nobody can fill the directory.
- [ ] `app` takes the marks before it reads the database for the file, and removes one only when neither the file on the disk nor the database takes its text for unread.
- [ ] Every new way to a file of `edge` that is not ours, and every new way that `app` replaces or deletes its own, has a test for whether the unread texts are closed. The app never opens one again by itself.
- [ ] No path leads to a file of such a text, and Caddy believes `X-Stuffcloud-Text` from `edge` alone.

## Reports about sites

For every pull request that touches `crates/edge/src/report_limits.rs`, `crates/edge-db/src/reports.rs`, `crates/core/src/site_report.rs` or `crates/app/src/report_files.rs` ([ADR 0082](../adr/0082-reports-about-sites.md)).

- [ ] The page and the answers are the same for every address. Nothing says whether there is a site, or that it has a password.
- [ ] A visitor reads that the report was sent only when it is on the disk.
- [ ] The directory never has more files than its largest number (one more for the second side), and no file goes to make room for another.
- [ ] `app` follows no link, waits for no pipe, believes no length and no name, and deletes a file only when the report is in the database or the file is none.
- [ ] A report that a script sends without the visitor seeing it is refused before it counts for a pace.
- [ ] The note is made harmless in `core`, and shown as text. It is in no log line, metric or audit row.

## Requests

- [ ] Method and path are compared with fixed texts as they arrive. Nothing decodes, cleans or shortens them.
- [ ] Every parser of something that a visitor sends is in `crates/core`, refuses instead of repairing, and has a fuzz target with seeds in both workflows.
- [ ] A header that appears twice is refused or counts as missing, never "the first one".
- [ ] Every `POST` goes through `check_origin` before anything is looked at or changed.
- [ ] No decision depends on `X-Forwarded-*`, except whose attempts are counted.
- [ ] Every loop, wait, list and body has a limit, and the limit is there before the work.
- [ ] What the head tells is checked before the body is read, and reading one needs a place for forms, never the last connections.
- [ ] Work that costs memory or time has a limit for each line over all sites, one for each site and one for the process. Right answers count too.
- [ ] No limit holds for everybody together because the client is unknown, except the pace of a site.

## Answers

- [ ] A listener that does not serve a site answers it like a name that does not exist: same status, headers and body, before a password, an origin or a form is looked at.
- [ ] When the file cannot be read, nobody gets in.
- [ ] Every answer has a header set of [hosting.md](hosting.md), section 6.4, and holds nothing of the request. The only exceptions are the answers that `hyper` gives itself (400,
  414, 431): it offers no way to add headers, they have no body, and Caddy refuses such requests before.
- [ ] No cookie but `__Host-stuffcloud-site` is read or set.

## Secrets and people

- [ ] No name of a site, address, path, query, cookie, password or hash is in a log line, an error text or a metric.
- [ ] No address is kept, not even hashed without the key of the process.
- [ ] Hashes are compared by `argon2`, and signatures by `constant_time_eq`.
- [ ] Password checks have few places, those of LAN and internet are apart, and a place is given back when the check is done.
