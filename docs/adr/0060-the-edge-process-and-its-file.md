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
   - One writer at a time, also when `serve` and a command on the host run together: whoever writes takes the file lock of ADR 0050, point 9, **then** reads the main database and the old file, and keeps the lock until the new
     file has its name and the directory is on the disk. Otherwise the slower one could bring an old state back, or both could write into the same `edge.sqlite3.new`. Without the lock within five seconds nothing is written
     or deleted, whoever asked gets an error, and the next pass tries again.
   - A site gets a password: first the file, then the route that makes Caddy ask. A site loses its password or goes offline: first the route, then the file. In between
     it is asked for too often, never too rarely.
   - When the file cannot be written and what it should say differs from what the old one says, `app` deletes the old one, which closes every site with a password. When both say the same, the old one stays: a full disk alone
     must not close sites. When the deletion fails too, whoever asked gets an error and the instance is not ready, as with a route that stays (ADR 0050).
5. **When one of the two is down, and after a restore.** Without `edge` Caddy answers `502` and nobody gets in. Without `app` the last file stays valid, so visitors get in as before. The file is no part of a
   backup, but it is still there when an older database is put back under it, so `app` has to notice that:
   - Every write puts a new random mark into the file. The main database gets it before, as the next one next to the last one, and drops the last one afterwards. When the file has neither of the two, or is missing without a
     note in the database that `app` deleted it, the database is another one: `app` makes new keys, so all cookies end, and the texts of decision 15 count as read. A crash between the steps is no restore, because then the file has
     one of the two. The table for the mark comes with the writer (part 2); a new format costs nothing (decision 3).
   - A password that was replaced since the backup counts again, as everything in an older database does.
   - Who puts back the whole volume, file and database together, gets marks that match. Nothing can notice that, so the instructions for a restore name the command that makes new keys and counts those texts as read.
6. **The cookie** is `__Host-stuffcloud-site`: the time it ends (12 hours after the password) and an HMAC-SHA256, cut to 192 bits, over this time, the version of the password and the host. So it counts for one site and one
   password, and says nothing about the visitor. Two cookies of this name count as none. `edge` reads and sets no other cookie.
7. **`app` makes the keys** with the random source of the system. They are in this file only. The newest signs, all of them count. The plan for part 2: a new one every 7
   days, the one before stays for 12 hours, and a command replaces all of them at once (also after a restore, decision 5).
8. **Attempts are slowed, never locked.** In memory only, for each side on its own:

   | What | Number |
   |---|---|
   | Wrong passwords of a client for a site before it waits | 5, then 1 second, doubling up to 60; forgotten after 15 minutes |
   | Wrong passwords of a line for a site before it waits | 20, then the same |
   | Attempts of a line for all sites together, right ones too | 30 at once, then 1 a second |
   | Attempts of everybody for a site | 30 at once, then 2 a second |
   | Password checks at once | 2 (`STUFFCLOUD_EDGE_PASSWORD_CHECKS`), 16 more wait for up to 3 seconds |
   | Password checks for one site | 1, and 7 more wait for it |
   | Connections at once | 128, one request each |
   | Forms at once | 32 of these |
   | Time | 5 seconds for the headers, 5 for the body, 15 for everything; Caddy waits 20 for an answer |
   | Size | 64 KiB of headers, 4 KiB of body (the longest form has 3,081 bytes) |

   A client is an IPv4 address or a /64 of IPv6, a line an IPv4 address or a /56, because one home line has 256 networks of the size of a /64. Both are kept as a hash with the site under a key that the process draws at its start. Neither
   an address nor a name is kept.
   - Right passwords count for the line, because whoever has a hundred sites knows a hundred of them, and a check costs the same.
   - **On the side of the internet a client without an address, or with one of a local network, has no rules of its own.** Then Caddy does not know the tunnel connector (`trusted_proxies`), everybody looks like one client, and a few wrong passwords of one would
     keep all others out. The pace of the site stays, and the log says so once an hour, without the address. The head of `serving.caddy` names the options.
   - **What the head of a form tells is checked before its body is read**: the site, the origin, the type, the length. Only then it takes one of the places for forms, so dripping bodies never take the connections that `/authorize` and the health check
     need. Caddy sends a form on when all of it is there (`request_buffers`).
9. **The port decides between LAN and internet.** The process has one TCP listener for each listener of Caddy, and each has limits of its own, so a flood from the internet does not
   keep the LAN waiting. No header is asked. On the side of the internet the question to the file has "and it is public" in it: an internal site takes the
   same steps as a name that does not exist and gets the same bytes. No password is checked for either.
10. **Method and path are compared with fixed texts as they arrive.** `GET /authorize`, `POST /.stuffcloud/unlock`, and `GET /healthz` on the LAN side only, for the health check of the container. Everything else is the page
    for an unknown address. That includes the routes for reports and for texts that are read once until they are built.
11. **Every `POST` needs the `Origin` of the site itself**, and `Sec-Fetch-Site: same-origin` when it is there. The scheme comes from the configuration, never from a header.
12. **`edge` stays small.** Never `stuffcloud-app` or `stuffcloud-db`; `scripts/ci/check_edge_dependencies.py` has the list of what it may name. It uses `hyper` without `axum`: three routes need no router, and
    `hyper` has the time limit for headers, which `axum::serve` does not offer. What a visitor sends is parsed in `crates/core`, with a fuzz target for each parser.
13. **The log names nobody**: which side, what was asked for, the status, the time. No site, address, path, query or cookie.
14. **From `edge` to `app`: files, not a database** (parts 3 and 4). `edge` gets two more directories, the only ones it can write to: one for reports, one for the marks that a text was read. Each has a largest number of files of its own, so a flood of
    reports cannot keep a mark from being written. If `app` had to open a database that a taken-over `edge` wrote, it would hand a hostile file to a large parser in C.
    - `edge` writes a report under a temporary name, brings it to the disk and renames it, so `app` never reads half of one. The name is random.
    - `app` reads both directories as hostile input. It opens a file relative to the directory with `O_NOFOLLOW` and `O_NONBLOCK`, so neither a link nor a pipe leads or holds it anywhere, asks the open file (`fstat`) whether it is a regular one, and reads
      up to the largest size plus one byte instead of trusting the size it is told. A report is strict JSON. A name is taken only in the one form that `edge` writes.
    - One pass looks at a limited number of entries, whatever they are, and goes on next time. What is no file of ours is deleted, or reported when that fails.
    - `app` deletes a report when it is in its own database, so nothing is lost while `app` is down.
15. **A text that is read once** (part 4) is read when the mark is on the disk: an empty file that is created only if it does not exist, with `fsync` of the file and of its directory **before** the text is sent. When that fails, nothing is sent.
    - `app` then takes the text out of the main database, writes the file for `edge` without it, and deletes the mark last. Any other order has a moment, or a crash, after which the text is there and the mark is not.
    - The directory of the marks is on a durable volume like the database, never on a `tmpfs`.
    - These texts are not in a backup. A copy of the database file has them all the same, so after a restore every one of them counts as read (decision 5). A lost text can be sent again, one that is read twice cannot be taken back.
16. **`edge` runs as a user of its own** (part 2), with a group that it shares with `app`: the file is `0640` and its directory `0750`, both owned by `app`. So `edge` cannot change its file even where the mount would let it, and cannot read
    the main database, which stays owner-only. Until then the writer makes the file `0600`.
    - **Without containers** nobody has set this up: a user of its own for `edge`, a read-only file system and no way out are then up to the operator. Run as the user of `app`, a taken-over `edge` reads the main database, and nothing of decision 1 holds.

## Addendum 2026-12-25: part 2

[ADR 0063](0063-the-password-of-a-site.md) says how `app` writes the file. It replaces the two orders of decision 4 by one (always the file first), says when a file that cannot be replaced stays,
leaves out the note of decision 5 that `app` deleted the file itself, and gives `edge` the group of `app` instead of one that only the two share.

## Addendum 2026-12-25: a network is a step too

The review of #520 kept everybody else out of a site from one /48: its 256 lines have four attempts a second together, and the site takes two. So decision 8 gets these steps, in place of the line "Attempts of
everybody for a site":

| What | Number |
|---|---|
| Attempts of a network (a /24 of IPv4, a /48 of IPv6) for a site, right ones too | 15 at once, then 1 in 2 seconds: a quarter of what the site takes |
| Attempts of a network for all sites together | 60 at once, then 5 a second |
| Attempts of everybody for a site | 15 at once, then 1 a second |
| **Reserve** of the site, for networks with fewer than 3 wrong passwords there in the last 6 hours | as much again |

- A cap for a network alone would fall to five networks. The reserve is what holds against several: a network that guesses gets three attempts out of it and then nothing for six hours.
- The memory stays bounded: 10,000 entries for each of these too, and the one that was quiet longest is forgotten.
- **What is left:**
  - Somebody with many networks. Each one takes three attempts out of the reserve in six hours, and the reserve gives one a second. So 10 networks can make others try again for about half a minute in six hours, 1,000 for about
    50 minutes, and 7,200 can keep new visitors out all the time. A provider with a /32 has 65,536 networks of this size, and a large botnet has enough of IPv4.
  - Whoever is in the network of an attacker shares its part. The reserve is closed to them, and one address there can take a good part of it.
  - Somebody who knows the password counts as no wrong one, so four networks of such a person can use up both halves.
  - An attacker who floods many sites at once can fill the places for the checks with some ten networks.
  - In all these cases whoever is in stays in, the owner gets no password shown or changed, and the LAN has limits of its own.

## Addendum 2026-12-26: ten minutes, and a group of its own

Both decided by the owner on 2026-12-25 (#104).

**The longest wait of a client is 10 minutes** instead of 60 seconds (decision 8). Everything else stays: 5 wrong passwords are free, 1 second first, doubling, forgotten after 15 minutes. A wait is always over at least 5 minutes before the failures are forgotten, so nobody starts anew by waiting.

- **The line (a /56 of IPv6) stays at 60 seconds.** A /56 is usually one home, but some mobile providers and hosters give each customer a /64 only. Strangers there would keep each other out for 10 minutes. The price: whoever has a whole /56 can go on guessing once a minute from fresh /64s, as before.
- **The price for a shared IPv4 address**, such as that of an office or of a mobile provider: one visitor can keep all others behind it out of a site, with 16 wrong passwords in 17 minutes and then one every 10 minutes. This was so before, with one a minute. Access that was given goes on for its 12 hours, and nobody else is affected.

**`edge` has a group of its own** instead of that of `app` (decision 16): the addendum of [ADR 0063](0063-the-password-of-a-site.md).

## The parts of H-19

1. This decision, `crates/edge`, `crates/edge-db`, the image and its tests. Done (#509). They are in use since part 2.
2. Done with [ADR 0063](0063-the-password-of-a-site.md): `app` writes the file (directory, lock, order, marks, keys, command), `edge` joins the dev stack with a user of its own, and `docker/caddy/Caddyfile.dev` gets the global options that the head of `serving.caddy` names; with the password of #53 in API and CLI
   (its page comes with #58), and the cookie on the privacy page.
3. Reports: the form, the directory for them, the way into the queue of [#55](https://github.com/Mozra-the-great/stuffcloud/issues/55).
4. Burn after reading (#53): the directory of the marks and decision 15.

## Consequences

- Positive: whoever takes over `edge` gets the hashes of site passwords and the keys of the cookie, and nothing of accounts. Nothing it can write is read by anybody.
- Positive: `edge` works for as long as `app` is down, and a restart of either needs no order.
- Negative: whoever takes over `edge` can make cookies for every site with a password until the keys are replaced. Something in this process has to know them.
- Negative: it also sees the names of all sites with a password, those of internal ones too, which nobody on the internet can find out otherwise.
- Negative: every change writes the whole file. With 10 000 protected sites that is a few megabytes.
- Negative: a visitor who logs in lands on the start page of the site, not on the page of the link. The form does not say where it came from, and a target
  in the request would be a way to send visitors elsewhere.
- Negative: a restart of `edge` forgets the attempts. One line cannot use up the 2 attempts a second of a site, but many lines together can, and who has a /48 of IPv6 has 256 of them. Then others have to try again; who is in stays in.
- Negative: people behind one IPv4 address, such as that of a mobile provider, share the numbers of a client and of a line.
- Negative: while `app` is between its two steps, or crashed there, a public site whose route exists but which is not in the file is told from a name that never existed by the order of the headers and a `Vary`.
- Negative: answers that `hyper` gives itself, to a request that is no HTTP (400) or has too many headers (431) or too long a target (414), have no header set and no body. It offers no way to add one. Caddy refuses such requests before.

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
