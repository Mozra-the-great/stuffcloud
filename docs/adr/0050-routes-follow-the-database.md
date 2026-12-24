# ADR 0050: The routes of the sites follow the database

- Status: Accepted (without the lock: addendum 2026-12-24)
- Date: 2026-12-24
- Decided in: issue [#47](https://github.com/Mozra-the-great/stuffcloud/issues/47) (H-03). Supersedes decision 6 of
  [ADR 0049](0049-how-caddy-learns-which-sites-exist.md) (the order of the steps) and decides its open point "when `app` compares".

## Context

[ADR 0049](0049-how-caddy-learns-which-sites-exist.md) switches a site on with one empty file. The database decides which files there
should be, so the two can disagree: after a crash between the two steps, with a full disk, a mount that is missing, a second process that
writes (a host command), or somebody who touches the directory. One direction is worse: a site that should be gone and is served.

ADR 0049 wanted a site closed by "the route first, then the database". Seen up close that is the wrong way round. When the write to the
database then fails or is refused, the site is down for no reason. After a crash between the two nothing says that it was to go, and the next
comparison puts it up again. A removal in the middle of a database transaction makes every other write wait for a disk. And each kind
of write (a zone switched off, an account deleted with twenty sites) would have to know its files beforehand.

## Decision

1. **The database first, then the files, then the answer.** The committed row is the memory of what has to happen: whatever goes wrong
   after it is done later. Whoever takes a site away gets a success only when its file is gone.
2. **One pass does everything.** It reads from the database which files there should be, lists the directory and changes the difference. No write
   has a step of its own, so none can have the wrong one. Everything that closes a site comes first, in all zones, then
   everything that opens one. A site that changes its kind is one rename; when that fails, the old file is deleted.
3. **When it runs:** at the start before `app` listens, after each committed write to a zone or a site, every minute, and every five
   seconds while something is wrong. SQLite itself reports the writes (update and commit hooks), and the one function through which `app`
   uses the database reacts, so no write can be forgotten (point 5 is the one thing to add). A host command makes its own pass: `app` may not run.
4. **When a site stays,** because its file cannot be removed or the directory cannot be read, the request answers `503` `still-served`: saved, but
   maybe still served. `GET /readyz` answers `503`, and the log says it once a minute until it is over. A site that cannot be put
   *up* is an error in the log and a number in the metrics (`stuffcloud_site_routes_missing`), nothing more: nobody sees what they should not.
5. **The same request again gets the same truth.** Somebody who took a site down and got the `503` tries again. That changes nothing in the
   database, and must not look like a success. So each answer that says how a zone or a site is now (changed, already so, deleted, not
   there) makes a pass as well, and is `503` `still-served` while *any* site is left open. Exempt are dry runs, refusals, and making a site
   while the directory can be read: it takes nothing away, and its answer is needed. The database layer notes these answers where it gives
   them (`answers_for_routes`), because no hook sees a write that did not happen; a new operation on zones or sites has to do so too. Host
   commands do the same and end with an error.
6. **Every file stands for itself.** One that cannot be changed holds up no other. Taking away needs no space: deleting works
   on a full disk, making a file does not. Only where one site has several files does the order matter: the one that opens it furthest goes
   first, and while that one stays, the stricter ones stay too, because Caddy follows the strictest.
7. **A file nobody expects is removed,** and so is a link in its place. That holds for names that Caddy would look up, and only for them: anything
   else in the directory is left alone, so a wrong path in the configuration deletes nobody's files.
8. **`app` starts whatever the directory is like,** and never creates it. Without `app` nobody could take a site down, and a directory made
   in the place of a missing mount would look right and change nothing. Without `STUFFCLOUD_ROUTES_DIR` no routes are written; with zones
   the start warns about it.
9. **Two processes take turns** with a file lock in the data directory, and read the database only once they have it: the last one has seen
   everything. A lock that cannot be had within five seconds, or for lack of space, is not waited for any longer; the next pass mends it.
10. **A site without files is an unknown name.** Caddy asks for the directory of the site too. So it does not matter whether the files or the route come
   first, and a site whose files are lost gives nothing away.

11. **The sites of a disabled account are offline** and come back when it is enabled (owner's decision, 2026-12-24): an account is mostly disabled for
    abuse or because somebody else got into it, and then its sites are part of the problem. The state of the account
    ([ADR 0033](0033-account-administration.md)) is a condition of what is served; the sites are not changed. So a site
    that was internal, or in a disabled zone, is that again afterwards, and one that expired meanwhile does not come back. Disabling and enabling are
    answers in the sense of point 5 when the account has sites, also when they change nothing. The dry run says how many sites go or come back
    (`sites_offline`, `sites_online`), and the admin area says it before the admin confirms. Only persons can be disabled; a
    service account is not deleted while it has sites ([ADR 0052](0052-what-stays-of-a-service-account-and-of-a-former-app-address.md)), so its sites
    are taken offline one by one.

What a visitor gets while something goes wrong:

| What happens | A site that goes | A site that comes |
|---|---|---|
| Between the commit and the file (milliseconds) | Served as before; nobody was told that it is gone | Not served yet |
| `app` crashes there | Served as before until `app` is back; the start corrects it before it listens | Not served until then |
| Disk full | Gone | Not served; metric, log, tried again |
| Directory read-only or missing | Served as before; `503`, not ready, log, tried again | Not served; the write answers `503` as well when the directory cannot be read |
| `app` or the host command changes the database while the other one works | Gone when the answer is there | Served when the answer is there |
| The database cannot be read | Nothing is touched; not ready | Nothing is touched |

## Consequences

- Positive: a new kind of write cannot forget the routes, and a crash at any step ends right at the next start. Tests break the pass off
  after every step and make any set of steps fail: a visitor gets what was served before, what is wanted, or nothing.
- Positive: a restored database, or one edited by hand, is right after a minute.
- Negative: each write to a zone or a site compares everything. With 5,000 sites that takes about 10 ms (measured, release build, a normal disk);
  a pass per zone would be possible later.
- Negative: a crash in the window leaves a site up for as long as `app` is down. Its owner got an error or no answer, not a success.
- Negative: a stuck file makes other writes answer `503` too: every change of a zone, and the ones of point 5 for sites of other people. They are
  saved, and `still-served` says so. Whose site a file belonged to is not known any more once its row is gone.
- Negative: an operator who removes `STUFFCLOUD_ROUTES_DIR` leaves the files behind. The description of the variable says to empty the directory.
- `/readyz` is also the health check of the container. An orchestrator that restarts `app` for it gains nothing and loses nothing: the start makes a
  pass too. Caddy serves the sites meanwhile.

## Not decided here

- Expiry, blocking and passwords of sites (#49, #50) are conditions in the same query. An expiry is no write, so the site goes with the next
  comparison, a minute later at most, unless the job that expires sites writes a row, which it should.
  *Decided in [ADR 0056](0056-the-life-of-a-site.md): only the state `published` is served, and the pass that ends sites writes the state.*

## Alternatives considered

- **The route first, then the database** (ADR 0049): see the context.
- **A queue of changes in a table,** worked off in order: survives a crash as well, but not a directory that somebody changed, and needs the comparison
  anyway.
- **Refusing the write when the file cannot be removed:** the database would then say that the site is public, and nobody would try again.
- **Watching the directory** (inotify): finds foreign changes at once, but not on every file system, and the comparison is still needed.

## Links

- Code: `crates/app/src/site_routes.rs` (the pass), `crates/db/src/routes.rs` (what should be there, the hooks), `crates/core/src/site_route.rs`
  (the names and the order), `crates/core/src/caddy.rs` (decision 10).
- SPEC sections 4, 5.2 and 11; [hosting.md](../security/hosting.md) ZT-06.

## Addendum: without the lock, and the committed row (2026-12-24, #492)

- **A pass without the lock (point 9) takes files away and makes none,** not even by renaming one. What it read may be old, and a file it makes
  could bring a site back that the other process has just taken away. So a site that changes its kind meanwhile is offline until the next pass.
- **It is no success either.** The process with the lock may have read the database before the change and make the file again. So it is
  not known what is served, as when a directory cannot be read (point 4): the request answers `503` `still-served`, `GET /readyz` answers `503`, a
  host command fails, and the log names the lock. `app` tries again every five seconds, and the first pass with the lock makes everything right.
  The same holds when the lock file cannot be opened: nobody knows then whether another process works.
- **The committed row can only be the memory of what has to happen (point 1) when it outlasts a power failure.** The files do, they are
  synced. The database does since this addendum: `synchronous = FULL`
  ([ADR 0001](0001-stack.md), "Addendum: a commit outlasts a power failure").
- **A host command without `STUFFCLOUD_ROUTES_DIR` warns** when it changed a zone or a site, or found it as it should be: it changed the
  database only. It does not fail, because an instance may serve no sites.
