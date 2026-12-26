# ADR 0063: The password of a site, and how `app` writes the file for `edge`

- Status: Accepted
- Date: 2026-12-25
- Decided in: issues [#53](https://github.com/Mozra-the-great/stuffcloud/issues/53) (first and third task) and [#104](https://github.com/Mozra-the-great/stuffcloud/issues/104),
  part 2. The owner has not confirmed the numbers of decisions 2 and 5 yet
- Fills in decisions 4, 5, 7 and 16 of [ADR 0060](0060-the-edge-process-and-its-file.md) and changes the order in one of them (decision 3). Uses the
  lock and the passes of [ADR 0050](0050-routes-follow-the-database.md)

## Context

- ADR 0060 made `edge` and its file. This decision is about the other side: who may set a password, where it is kept, and how the file
  and the routes change together.
- A site with a password must never be served without the question for it: not at its first publish, not while it gets a password, not after a crash or a restart, and not when
  `edge` or its file is missing.

## Decision

1. **A password belongs to the site, and is no field of it.** `PUT` and `DELETE /api/v1/sites/{domain}/{name}/password`, and on the host `stuffcloud-app site set-password|remove-password <id>`. It is write-only: an answer, the
   audit log and the copy of an account say only that there is one (`has_password`). On the host it comes on stdin, never as an argument.
   - Whoever owns the site may set one, also when the zone does not let the account host any more, because that closes the site. **Removing** one opens it, so it needs the right to host, like `put-up`. An
     admin can take a site offline, but not set or remove its password; the operator on the host can do both.
   - Every `PUT` is a new password, also with the same text: each has a random version, which is in the cookie and in the `ETag` of the site. So all access with the old one ends.
2. **The rule**: 8 to 256 characters after NFKC, not one character repeated, no control characters, not on the breached list if the operator has one, and not the name or the address of the site. It is shorter than for an account (12), because it is passed on to people, opens one
   site, and `edge` lets everybody together try two a second, on each of its two listeners. A short list of common passwords for everybody comes with [#513](https://github.com/Mozra-the-great/stuffcloud/issues/513).
   - It is hashed with Argon2id with the settings of the instance, **in the queue of the logins**. All sites together have one hash at a time, running or waiting, and four more wait for that. So a login has at most one of them before it, however many passwords
     somebody sets. The cheap checks come before: the pace of the account (that of ADR 0057), whether the site is there, its `ETag`, the rule.
3. **One pass, one lock, one read: first the file, then the routes.** The pass of ADR 0050 takes the lock, reads the routes and the passwords from the database at once, brings the file to that state and then the routes. ADR 0060 had two orders, one for a new password and one for a
   password that goes. One is enough, because every moment between the two steps is closed:

   | Change | Between file and route a visitor gets |
   |---|---|
   | first publish with a password, `put-up` | the address is unknown |
   | first password of a site that is online | the site as before; nobody was told that it has a password |
   | another password | the question for the new one |
   | the password goes | 404: Caddy asks, and `edge` does not know the site any more |
   | offline, deleted | 404 |

   - The route has the kind `…-protected`, which makes Caddy ask. It comes from the same row as the password. Of two files for one site Caddy follows the stricter one (ADR 0049).
   - **The answer to a request comes after the pass.** A crash between the database and the pass leaves everything as it was before **every kind of change**, for as long as `app` is down, and nobody got a success:
     a site without its first password is still open, an old password and old cookies still count, replaced keys too, and a site that was deleted, taken offline or made internal, or whose owner was disabled, is still served (ADR 0050). The first pass of the next
     start comes before the first request. The same holds while an answer is `503 still-served`.
   - Without the lock the file stays as it is, because its holder may write a newer one. Routes that have to go do go, so a site that got its first password is closed. Whoever asked gets `503 still-served`.
4. **When the file cannot be written**, the old one stays only if it is from this database and everything in it still holds. Then only what is new is missing, and those sites are closed. Otherwise (a site is gone, a password or the keys were
   replaced) it is deleted, which closes every site with a password. When that fails too, the write is answered with `503 still-served`, `/readyz` says 503, and the pass is tried again every 5 seconds. So a full disk closes no site that nobody
   changed, and an old password never counts longer than the answer says.
5. **Keys**: 32 random bytes with the time they were made. After 7 days there is a new one; the one before counts for 12 hours more, as long as a cookie lives. What counts is the distance between two times, so a clock that was wrong
   keeps no key for ever. `POST /api/v1/admin/pass-keys/replace` (`admin:zones:write`) and `stuffcloud-app site replace-keys` make new ones at once.
6. **Marks**: the table `edge_file` has the last mark and the one on its way (ADR 0060, decision 5). They are moved only if nobody changed them since they were read, so keys that somebody asks for during a pass are not lost. A file with another mark, a missing
   one and a broken one all mean new keys: there is no note that `app` deleted it, because the only price is that visitors give the password again. Texts that are read once (part 4 of H-19) will need that note, or something better.
7. **`STUFFCLOUD_EDGE_DIR`** says where the file is. It cannot overlap with one of the other directories, and needs `STUFFCLOUD_ROUTES_DIR`. **Without it nobody can set a password** (`409 site-passwords-not-configured`, and `site_passwords: false` in
   `GET /api/v1/hosting`), but one can be removed. If it is taken away later, the routes still ask, so nobody new gets in, and `app` and the host commands warn.
8. **Rights**: the file is `0640` and belongs to `app`. `edge` runs as a user of its own **with the group of `app`**. The main database stays `0600`, and `edge` does not get that directory.
   A third group for the two would need the setgid bit on the directory, which a named volume does not keep.

## Consequences

- Positive: a failure at any step, and the end of the process there, is a test (`crates/app/src/protected_sites_tests.rs`), next to one with the real `app`, `edge` and Caddy (`tests/serving/test_site_passwords.py`).
- Positive: an instance that never sets `STUFFCLOUD_EDGE_DIR` behaves as before.
- Negative: every change of a site with a password writes the whole file.
- Negative: each site with a password costs `edge` the memory of the Argon2 settings of the instance for a check. Whoever raises them raises the memory of `edge` too ([EDGE.md](../EDGE.md)).
- Negative: `edge` and Caddy have the same group. Neither gets the directory of the other, but without containers this is up to the operator.

## Alternatives considered

- **The password as a field of the site document**: a `PUT` of the visibility would have to say what happens to the password, and a dry run would show a difference that nobody can read.
- **Closing the route before the database is written**, so that even the crash of decision 3 leaves nothing open: the lock would have to be held over the write, and a pass of the scheduler or a refused write would have to open the
  site again. It would protect somebody who was told nothing.
- **An own pool for the hashes of sites**: more memory at the same time than the operator allowed.
- **Passwords that `app` makes**: safer, but the owner wants to pass on something that can be said.

## Addendum: `edge` has a group of its own (2026-12-26, #104)

The owner decided on 2026-12-25 that `edge` reads its file through a group of its own. Decision 8 gave it the group of `app`, because a third group seemed to need the setgid bit on the directory, which a named volume does not keep. It does not need it:

1. **The group of the directory is the group of `edge`.** `app` gives every new file to it before the file has its name (`0640`). Whoever owns a file may give it to a group that they are in, without root, so `app` has the group of `edge` as an additional one. There is no setting for
   the number: the directory says it, and a named volume keeps owner, group and `0750` from the image.
2. **Nothing else of `app` belongs to that group.** New files get the first group of `app`, so only what it gives away on purpose has the other one. The database stays `0600`, and so is the lock file of the routes, which everybody could open and hold before. The files and routes of sites are `0750` and `0640` for the group of `app`, which Caddy has.
   Before, a taken-over `edge` could have read these if it had got at them; what kept it away were the mounts alone.
3. **A directory that gets another group** is noticed by the next pass: the same file is written once more, with the same keys.
4. **When the group is missing, nothing opens, and the log says which one.** `edge` reads the file once at its start and names the groups of directory and file. `app` names the group that it is not in, and warns when the directory still belongs to its own.
5. The hardening gate refuses a service that has the group of a service with another user, a user without a group, and every additional group but that of `app`.

What proves it: tests without root use a second group of whoever runs them (`tests/serving/test_site_passwords.py` looks at every file of the real `app`), and the dev stack looks at all four volumes with the user and group of `edge`.

- Negative: an instance that already has `edge` needs a step by hand ([EDGE.md](../EDGE.md), "Updating"). Until it is done, sites with a password are closed.
- Negative: `app` is in the group of `edge`. That gives `app` nothing that it did not have, and `edge` owns no files.
- Alternative: a variable with the number of the group. It would have to match the directory, which already says it.
