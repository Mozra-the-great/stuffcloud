# ADR 0060: The `edge` process and the file that `app` writes for it

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#104](https://github.com/Mozra-the-great/stuffcloud/issues/104) (H-19), part 1. The owner has not confirmed the numbers of
  decisions 6 and 8 yet
- Fills open points of [ADR 0006](0006-edge-and-core.md) (how `edge` gets its data, the routes) and answers HT-11 of [hosting.md](../security/hosting.md)

## Context

- `edge` is the only stuffcloud process that the internet can reach (ADR 0006). It asks for the password of a site, and later takes reports and hands out texts that can
  be read once.
- ADR 0006 gave it the database "read-only apart from the tables it writes". SQLite has no rights for single tables: whoever can open the file can read all of it, with
  accounts, sessions and password hashes, and whoever can write it can write all of it.
- `edge` must work while `app` is stopped. A site that is taken offline must be gone, whatever else fails.
- Caddy asks `edge` before every request to a site with a password, with the visitor's `Host` and cookies, and passes three routes on to it (ADR 0049). It has one port of
  `edge` for each of its two listeners.
- No site has a password yet. The fields for owners come with [#53](https://github.com/Mozra-the-great/stuffcloud/issues/53).

## Decision

1. **`app` writes a small file, `edge` reads it.** `edge.sqlite3` lies in a directory of its own (`STUFFCLOUD_EDGE_DIR`). It has the sites with a password (host, public or not, the
   hash, the version of the password) and the keys that sign the cookie, and nothing else. `edge` gets this directory read-only and no other one. The schema, the
   writer and the reader are the crate `crates/edge-db`, which knows nothing of `crates/db`.
2. **The file is replaced, never changed.** `app` writes a whole new one next to it, brings it to the disk and renames it. So a reader sees the old or the new state. There is no lock
   to wait for, no `-wal` file that a read-only mount could not open, and nothing to repair after a crash of the writer, which only `app` could do. `edge` opens the file for every
   request and keeps nothing of it, so a change counts at once.
3. **What cannot be read opens nothing.** A missing or damaged file, another format or no key: every site with a password answers `503`, and so does every other name, so the answer
   tells nothing. A name that is not in the file is unknown (`404`). A new format needs no migration, because `app` writes the file anew at its start.
4. **What `app` has to do, in which order** (part 2). It writes the file at its start, after each change before it answers, and with its regular pass, always from the main database.
   - A site gets a password: first the file, then the route that makes Caddy ask. A site loses its password or goes offline: first the route, then the file. In between
     it is asked for too often, never too rarely.
   - When the file cannot be written, `app` deletes it, which closes every site with a password. When that fails too, whoever asked gets an error and the instance is not ready, as with a
     route that stays (ADR 0050).
5. **When one of the two is down.** Without `edge` Caddy answers `502` and nobody gets in. Without `app` the last file stays valid, so visitors get in as before. The file is no part of a
   backup. After an older database is restored, `app` writes the file from it with new keys. A password that was replaced since then counts again, as everything in an older
   database does; an old cookie does not, because its key is gone and the version of a password is random and not a number that could come back.
6. **The cookie** is `__Host-stuffcloud-site`: the time it ends (12 hours after the password) and an HMAC-SHA256, cut to 192 bits, over this time, the version of the password and the host. So it counts for one site and one
   password, and says nothing about the visitor. Two cookies of this name count as none. `edge` reads and sets no other cookie.
7. **`app` makes the keys** with the random source of the system. They are in this file only. The newest signs, all of them count. The plan for part 2: a new one every 7
   days, the one before stays for 12 hours, and a command replaces all of them at once.
8. **Attempts are slowed, never locked.** In memory only, for each side on its own:

   | What | Number |
   |---|---|
   | Wrong passwords of a client for a site before it waits | 5, then 1 second, doubling up to 60; forgotten after 15 minutes |
   | Attempts of everybody for a site | 30 at once, then 2 a second |
   | Password checks at once | 2 (`STUFFCLOUD_EDGE_PASSWORD_CHECKS`), 16 more wait for up to 3 seconds |
   | Connections at once | 128, one request each |
   | Time | 5 seconds for the headers, 15 for everything |
   | Size | 64 KiB of headers, 64 KiB of body |

   A client is a hash of its address (IPv6: its /64) and the site under a key that the process draws at its start. Neither an address nor a name is kept.
9. **The port decides between LAN and internet.** The process has one TCP listener for each listener of Caddy, and each has limits of its own, so a flood from the internet does not
   keep the LAN waiting. No header is asked. On the side of the internet the question to the file has "and it is public" in it: an internal site takes the
   same steps as a name that does not exist and gets the same bytes. No password is checked for either.
10. **Method and path are compared with fixed texts as they arrive.** `GET /authorize`, `POST /.stuffcloud/unlock`, and `GET /healthz` on the LAN side only, for the health check of the container. Everything else is the page
    for an unknown address. That includes the routes for reports and for texts that are read once until they are built.
11. **Every `POST` needs the `Origin` of the site itself**, and `Sec-Fetch-Site: same-origin` when it is there. The scheme comes from the configuration, never from a header.
12. **`edge` stays small.** Never `stuffcloud-app` or `stuffcloud-db`; `scripts/ci/check_edge_dependencies.py` has the list of what it may name. It uses `hyper` without `axum`: three routes need no router, and
    `hyper` has the time limit for headers, which `axum::serve` does not offer. What a visitor sends is parsed in `crates/core`, with a fuzz target for each parser.
13. **The log names nobody**: which side, what was asked for, the status, the time. No site, address, path, query or cookie.
14. **From `edge` to `app`: files, not a database** (parts 3 and 4). `edge` gets a second directory, the only one it can write to. A report is a file with a random name; `app` reads it as hostile input
    (no links, a largest size, strict JSON), puts it into its own database and deletes it, so nothing is lost while `app` is down. A number of waiting files is the limit. That a text was
    read is an empty file that is created only if it does not exist, and is on the disk before the text is sent. If `app` had to open a database that a taken-over `edge` wrote, it would hand a
    hostile file to a large parser in C.

## The parts of H-19

1. This decision, `crates/edge`, `crates/edge-db`, the image and its tests. **Nothing uses them yet:** `app` writes no file, no site can get a password, and `edge` is in no compose file.
2. `app` writes the file (directory, order, keys, command), `edge` joins the dev stack; with the password fields of #53 in API, CLI and web app.
3. Reports: the form, the outgoing directory, the way into the queue of [#55](https://github.com/Mozra-the-great/stuffcloud/issues/55).
4. Burn after reading (#53).

## Consequences

- Positive: whoever takes over `edge` gets the hashes of site passwords and the keys of the cookie, and nothing of accounts. Nothing it can write is read by anybody.
- Positive: `edge` works for as long as `app` is down, and a restart of either needs no order.
- Negative: whoever takes over `edge` can make cookies for every site with a password until the keys are replaced. Something in this process has to know them.
- Negative: every change writes the whole file. With 10 000 protected sites that is a few megabytes.
- Negative: a visitor who logs in lands on the start page of the site, not on the page of the link. The form does not say where it came from, and a target
  in the request would be a way to send visitors elsewhere.
- Negative: a restart of `edge` forgets the attempts, and many addresses together can use up the 2 attempts a second of a site. Then others have to try again; who is in stays in.
- Negative: while `app` is between its two steps, or crashed there, a public site whose route exists but which is not in the file is told from a name that never existed by the order of the headers and a `Vary`.
- `app` and `edge` run as the same user, because the file is readable by its owner only.

## Open points

- Whether Caddy or `edge` sends a text that is read once (part 4). `edge` should not get the files of sites.
- What a visitor sees who got in while the password changes, beyond being asked again: [#53](https://github.com/Mozra-the-great/stuffcloud/issues/53).
- Metrics of `edge`: H-16.

## Alternatives considered

- **The main database, read-only**: all accounts, sessions and hashes for whoever takes over `edge`.
- **A second database in place, with WAL**: a reader needs to write `-shm`, or the files have to exist before it starts, and the last writer removes them. With a rollback journal, a crash of `app` leaves a journal that `edge` cannot roll back
  and a site that nobody can open.
- **A JSON file that `edge` keeps in memory**: it has to notice changes, and one that it misses leaves a site open. Reading all of it for each file of a site costs more than a look into an index.
- **Asking `app` over HTTP**: `edge` would stop with it, and would have a connection to the process it is kept away from.
- **A header of Caddy that names the listener**: one missing `header_up` and the internet is the LAN.
- **Sessions of visitors in a table**: `edge` would have to write, and to keep something about visitors.
