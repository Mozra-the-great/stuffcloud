# ADR 0048: How sites lie on the disk, and how one is replaced

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#48](https://github.com/Mozra-the-great/stuffcloud/issues/48) (H-04). Fills the open point "the exact
  trait signature" of [ADR 0003](0003-storage-abstraction.md), whose decisions stay.

## Context

ADR 0003 puts the files of hosted sites behind a trait, with the local file system as the only backend. Caddy serves the
files alone ([SPEC 4](../SPEC.md#4-architecture-overview)): it knows nothing of a publish that is going on, of a crash, or of a
row in the database. So the directory itself has to be right at every moment, and the layout and the modes are a contract
with Caddy, with the backup and with every existing instance.

The names come from uploads. In addition the threat model ([HT-07, HT-08](../security/hosting.md)) wants a link that somebody
planted in the store to be neither served nor followed.

## Decision

1. **Drafts and sites.** Files are added and deleted only in a *draft*, which nobody serves. `publish` turns a draft into the
   site as a whole, `unpublish` turns the site into a draft, `remove` deletes it. A served site never changes file by
   file. The caller draws the id of a draft and stores it before the call, so a crash leaves nothing the database cannot
   find. **While the draft exists, the publish has not happened**; that is how a caller finds out after a crash or an error.
2. **Layout.** Below one root, on one file system:

   | Path | What |
   |---|---|
   | `<root>/<site base>/<name>/` | a published site, nothing else in it |
   | `<root>/.work/` | drafts, files being received, trash, the lock; mode 0700 |

   A rename works only within one file system, so `.work` cannot be elsewhere. It is no DNS name.
3. **A site is replaced by swapping two directories** (`renameat2` with `RENAME_EXCHANGE`, Linux). There is no moment without the
   site and no mixture in the directory. The old version is marked first (sticky bit), so that after a crash the
   directory in the place of the draft is known as the old version and not published again. Losing the mark (a
   backup without modes) keeps a version too many, never one too few. `open` tries the swap on two empty directories;
   where it is missing, the old version is moved away and the new one in, and a crash between the two is undone at the
   next `open`. `replaces_in_one_step()` says which it is.
4. **No path is ever resolved.** Every name is opened relative to an open directory, without following links
   (`cap-std`, `openat2`), and what was opened is looked at again: only directories and plain files with a single name.
   Anything else is `Foreign`, for a read as for a publish. There is no `unsafe` in our code; `cargo deny` passes without an
   exception.
5. **Names that a file system could take for one are refused** when the second one is stored, on every platform: compared
   without case, in NFC, `ß` like `ss`; and a name cannot be a file and a directory. The rule is wider than any file
   system's, so an export unpacks everywhere.
6. **Modes are set, not left to the umask:** directories 0750, files 0640. Others have nothing and nothing is executable. **The
   web server runs with the group of the app**, best as another user, and mounts the store read-only.
7. **Usage is counted from the disk** when it is asked for and at a publish, never carried along. Limits (bytes, files,
   directories) are checked before the bytes are written; uploads into one draft count together. Directories have a limit of their
   own because each takes a block and an inode: 5 000 empty files in paths of their own could take 155 000 of them.
8. **`put` returns after the file and its directory are on the disk** (`fsync`). Without it, a power failure could leave
   an empty file in a draft that is published later.
9. **The files of a replaced or removed site stay for 10 seconds**, in the trash. A web server looks a path up and then
   opens it, and one that has just started with the old version still finds its files. `sweep` deletes them; it has to run
   regularly.
10. **One process per store**, held by a file lock. `edge` and Caddy only read.

## Consequences

- Positive: a crash at any step leaves the whole old or the whole new version; tests stop before, and fail, every single
  step the store does to the disk.
- Positive: taking a site offline and bringing it back is a rename, whatever its size.
- Negative: a site is uploaded whole; changing one file means a new draft with all of them.
- Negative: an upload of many small files waits for the disk: 5 000 files of 4 KiB one after the other took 20 s on a
  development machine, their publish 40 ms. Uploads into one draft can run at once.
- Negative: the trait hides where the files are, but an S3 backend needs another way to serve them (open in ADR 0003).

What this does **not** promise:

- **One page view is several requests.** A browser that loads the page before a publish and the stylesheet after it gets
  one from each version. Each single file is whole.
- **Without the swap there is a gap**: on other systems than Linux, on ZFS before 2.2 and on some network file systems a
  site that is replaced is missing for the time between two renames. Its first publish and taking it offline are one
  step everywhere.
- **Whoever can write into the store as the app can publish what they like.** The checks keep the *app* from being led
  outside. They run at the publish and at each read of the app, not when Caddy reads: a link planted into a published
  site later is followed by Caddy. So nobody but the app may write there.
- `usage` is the size of the contents, not of the blocks and inodes they take. While a file is replaced, both versions
  take space.
- **Windows is for development.** The tests pass there, by hand and not in CI. A directory with an open file cannot be
  renamed (a publish then fails and the old version stays), a directory cannot be flushed, modes do not exist, lookups ignore
  case, and there is no swap.

## Open points

- The limit for directories needs a number next to the quotas of SPEC 8.4; decided with the quotas,
  [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50).
  *Done with [ADR 0057](0057-hosting-in-the-running-app.md): `site_folders`, 5 000.*

## Alternatives considered

- **A symlink to the current version** (`site -> versions/7`): replacing it is atomic everywhere. But then the store
  creates links that Caddy has to follow, which HT-07 rules out, and Caddy could not tell ours from a planted one.
- **Two renames only**: simple, but the site is missing in between at every publish.
- **A journal file for the state of a publish**: it cannot change in the same step as the swap; the mark moves with the
  directory.
- **Comparing inode numbers after a crash** instead of the mark: they change with a restored backup.
- **Usage in a counter**: faster, but wrong after the first failure between the file and the counter. Counting 5 000 files
  took 20 to 35 ms.
- **`syncfs` once at the publish** instead of `fsync` per file: much faster for many small files, but an upload that was
  confirmed could be damaged by a power failure before the publish, unnoticed.
- **`rustix` alone**: less code below us, but only for Unix; `cap-std` brings the same rules to Windows.

## Links

- `crates/storage/`; the suite for every backend: `crates/storage/tests/contract/`
- [SPEC 4](../SPEC.md#4-architecture-overview), [5](../SPEC.md#5-network-zones-domains-and-addressing),
  [9](../SPEC.md#9-data-model-sketch), [ADR 0003](0003-storage-abstraction.md), [threat model](../security/hosting.md)
- Users: [#47](https://github.com/Mozra-the-great/stuffcloud/issues/47), [#49](https://github.com/Mozra-the-great/stuffcloud/issues/49),
  [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50), [#60](https://github.com/Mozra-the-great/stuffcloud/issues/60)

## Addendum: what the check after the merge found (2026-12-24, #468)

No decision changes. Four gaps in them are closed:

- **A draft is not discarded before its failed publish is undone** (decisions 1 and 3). Where a site is replaced in two steps,
  an error after the first one could leave the old version moved away. The draft is the only sign that the publish has not
  happened, so a `discard` right after the error made the old version look replaced, and it was deleted. Now every error
  moves it back at once, and `discard` does it first when that failed. When it fails again, `discard` returns the
  error and the draft stays. Discarding the draft after a failed publish is safe, in one step and in two.
- **How to look for leftovers.** `drafts()` and `sites()` are there to be compared with the database, and a comparison in the
  wrong order deletes what came into being in between; with an older copy of the database it deletes every newer site. The
  rule: write the intention into the database before the call to the store; list the store first and read the database
  after it; delete only what was unknown in several comparisons; and never many at once, but stop and ask the operator.
- **`unpublish` waits for whoever walks through the site** (`list`, `usage`, or looking up a file), a few milliseconds.
  The site becomes a draft that can be changed, and they would have seen a mixture. A file that is open does not hold it
  up, and Caddy is not asked: it reads single files.
- **`discard` reports only that the draft is still there.** What cannot be deleted from the trash is reported by `sweep`.
  `discard` also returns after the disk knows that the draft is gone, as everything else does (decision 8).

## Addendum: something foreign in the place of a site (2026-12-24, #476)

No decision changes. This is about a site that is replaced in two steps (decision 3), and about answers after an error:

- **One site must not take the others offline.** When something that is not ours stands where an old version has to go back, `open`
  still starts, `sweep` still cleans up and returns the error at the end, and only changes of that site are refused, with
  `Foreign` and the place, `<site base>/<name>`. `unsettled()` lists such sites without reading the disk, for a health check, a
  metric or an admin page. The names in it are for the operator, not for a visitor.
- **Refused as well: publishing another site from the draft of that publish.** The draft would be gone, and with it what says that
  the old version has to come back. When it cannot be read what was moved away, every change of a site is refused, because it may be
  that one.
- **A directory in the place is foreign too.** It was taken for a newer version, even an empty one, and the old version went to the trash.
  There can be no newer one: `create` and `unpublish` make no draft under an id for which an old version is still kept.
- **The 10 seconds of decision 9 hold after a failed sync too**, and the old version goes only after the disk knows the new one, whether
  `sweep`, `discard` or `open` does it. After a swap nobody knows which site base it was, so all of them are written; that
  happens only after a failure or a crash.
- **`discard` finishes the publish of its draft too** when the draft is gone because that has happened, and returns the error when it cannot.
  Until now it reported only that the draft is still there.
- **An answer that says that the work is done lasts, like `Ok`**: `DraftExists` of `create` and `unpublish`, `DraftNotFound` of `publish`, and
  the `Ok` of a `delete` for a file that is not there.
- **The directory of a site base is noted before its first site is moved in**, also when an earlier attempt had made it.

What an operator does about it: [SPEC 11](../SPEC.md#11-operations).

## Addendum: a site that was taken away by hand (2026-12-24, #486)

No decision changes. Again about a site that is replaced in two steps (decision 3):

- **An old version is not thrown away while the new one is missing.** After a publish that succeeded, the old version can still lie in
  `.work/moved` for a while, next to a healthy site. The steps for the operator called the new version "in the way" there; whoever followed them
  took the site offline, and the next `sweep` deleted the old version as replaced. Now the store throws it away only when the new one is in
  its place. Otherwise it keeps it and reports the site in `unsettled()` as `missing`, and changes of that site are refused with `Missing`. It does not
  put the old version back by itself: it cannot know whether somebody wanted the site gone.
- **`remove` ends that state** and deletes the version that was kept, because it says that the site is to go. Putting the new version back
  ends it as well.
- **The disk knows that the old version is gone before the site can be taken away.** Otherwise a removed site could seem to be missing
  after a crash. One more `fsync` for each publish in two steps.
- **`unsettled()` also says when it cannot be read what was moved away**, with an entry without a draft. Until now the list was empty
  after such an `open`, although every change of a site was refused.
- **The root is noted before an old version goes back**, as before a publish.
- **Nothing else belongs in the root of the store.** After a swap whose end failed every site base is written to the disk, and a
  directory that cannot be read there stops that. Skipping it would be wrong: it may be the base that matters.

## Addendum: room, pages and what `Full` says (2026-12-25, #503)

No decision changes. The trait gets what [ADR 0057](0057-hosting-in-the-running-app.md) needs:

- **`free()`** says how many bytes and files still fit, as far as the backend can tell. The file system is asked with `fstatvfs`, for what a program without special rights gets.
- **`page()`** gives the files of a version after a path, at most as many as asked for, and says whether there are more. It holds no more than that in memory; `list()` stays for the copy of an account.
- **`put` answers `Full` only when nothing has changed.** The last sync comes after the rename. When the disk is full there, the file may be in its place, so the answer is `Io` like for every
  other error after a change. Whoever counts takes only `Io` for "nobody knows".
- **`id()`, `set_id()` and `is_handed_over()`** tell which database the store belongs to: the file `.work/store-id`, written next to its place and moved there. What stands there and is no id is
  `Foreign`. `.work/hand-over` is made by the operator, and `set_id()` removes it last.
