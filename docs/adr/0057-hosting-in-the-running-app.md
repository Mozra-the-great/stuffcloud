# ADR 0057: Hosting in the running app: who touches the store, how an upload finds room, and what goes on by itself

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#49](https://github.com/Mozra-the-great/stuffcloud/issues/49), part 2, with the limits of an upload from
  [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50). The owner has not confirmed the numbers of decision 6 yet
- Addendum of 2026-12-25 ([#503](https://github.com/Mozra-the-great/stuffcloud/issues/503)): what one account can take from the others, and which
  directory belongs to which database
- Addendum of 2026-12-26 ([#544](https://github.com/Mozra-the-great/stuffcloud/issues/544)): the pace of files and large archives
- Fills open points of [ADR 0048](0048-filesystem-storage.md) (a limit for directories) and [ADR 0056](0056-the-life-of-a-site.md) (part 2)

## Context

- The database knows the life of a site (ADR 0056), and the store can hold and publish its files (ADR 0048). Nothing in the app used either.
- The store belongs to one process. It deletes a site by its name, so a deletion that comes late can hit the next site of that name.
- A client can go away at any moment, send as slowly as it likes, and send many files at once.
- A disk can be full, broken, or not mounted at all, and an empty directory looks like a store without sites.

## Decision

1. **Hosting is on when `STUFFCLOUD_SITES_DIR` is set.** Without it nobody can make a site or send files, and the answer says so
   (`hosting-not-configured`). What takes a site away works without it. The start does not wait for the store, because it counts every new version file by file (decision 10).
   Until it is open, and when it cannot be opened, what needs it gets `503`, a metric and the log say so, and the app tries again every minute. The rest of the app is
   there. The directory must be neither the one of the data nor inside it nor around it, or the start is refused: Caddy reads it, and would have the database.
2. **One task deletes sites in the store, one after the other.** It is the only place that calls `remove`. Requests write down what has to go and wake it. No
   time limit is around its calls, because one that is given up may go on. The commands of the host never open the store: they change the
   database and what is served, and the running app does the rest within a minute.
3. **A second task does what the clock demands**, in the database only: it ends sites, deletes them after the grace, drops new versions that nobody has touched for
   7 days (decided by the owner), and deletes sites that were never published and have no version for 7 days. Until then a new version counts for the storage of
   its account, so its owner sees it with the site and can drop it at any time, also in a zone where the account may not host any more. Every step is one transaction that looks again, so a second process doing the same
   changes nothing twice.
4. **What has been begun does not depend on the request.** Starting a version, sending a file and publishing each run in a task of their own. A publish goes: the
   store has the version, the database notes the intention, the store publishes, the database notes the result. It is given up only when the version itself is at fault
   (too large, a planted link, a name that collides). After an error of the disk it stays begun and is repeated each minute and at the start. The database keeps who began a publish, a session or a token, until it is finished,
   so the audit log names them also when the app finishes it after a restart. When
   only the route could not be written, the publish has happened, and the routes follow by themselves (ADR 0050).
5. **A file finds its room before its first byte.** An upload says its size (`Content-Length`, otherwise `411`). One transaction compares the size with what the site and the
   account have left and reserves it, so two uploads at once cannot both take the last megabyte. The store counts again while it writes, and has the last word. Afterwards the
   reservation becomes what the store did. New versions count; files that wait for their deletion count for nobody. Replacing a file needs room for both. When the disk
   fails, the reservation stays until the next start, which counts every version again.
6. **Limits.** The settings group `quotas` has them for each account. The per-account exception and anonymous sites are left to #50 and #54.

   | Field | Default | Range |
   |---|---|---|
   | `site_megabytes`: one version of a site, 1 MB = 1 000 000 bytes | 200 | 1 to 100 000 |
   | `site_files` | 5 000 | 1 to 100 000 |
   | `site_folders` | 5 000 | 1 to 100 000 |
   | `storage_megabytes`: everything of an account | 5 000 | 1 to 100 000 000 |

   Not settings: 32 uploads at once, 4 for one account; 30 seconds without a byte or one hour in all end an upload; an account makes 20 sites at once, then one a minute.
   16 other requests that use the store run at once, 4 for one account: to list files, to remove one, to start or to publish a version. More get `429`. Each of them can go through a whole site
   and has a thread of the pool that the database needs too, so with the uploads they stay far below the 512 of the pool. The place belongs to the work: it is given back when the store is done, not
   when the client goes away. Lists of files come in pages of 200 at most. A lower limit deletes nothing.
7. **The writable state of a site is its visibility.** Its end, offline and online, and new versions are actions: they depend on the time or on what the site is right now. A site
   of somebody else is answered like one that does not exist. Only whoever takes a name learns that it is taken.
8. **Every write needs an account** (`Requirement::Account` in the table of routes), whatever the zone says about anonymous hosting. The permission `sites:write` of the
   matrix stays open to everybody for #54, and the table is the place that closes it until then. Zone rules are asked at the creation, at the change to public and at the publish.
9. **Admins act on sites by id, with `admin:zones`**: list, look, take offline, delete. They cannot publish, extend or read the names of files.
10. **The database and the store are compared before anybody can send files.** Versions that only the database knows are dropped, except one that was being published, which is done.
    Up to 10 versions that only the store knows are deleted; more than that means that an older copy of the database was brought back, so they stay and the log says so.
    The store is not asked for the files of a site that was never published: what lies there under its name is of somebody who had it before.
    When the store has no site at all and the database knows sites with files, the store is not used: probably a disk is not mounted (more than that: second addendum, #503). A *site* that only the
    store knows is never deleted.
11. **No name of a site or a file is in the log or in a metric**; the log has the numbers of rows. The one exception is the line for a publish that needs the operator, who has to
    find the directory ([SPEC 11](../SPEC.md#11-operations)). It is written when their list changes.

## Consequences

- Positive: a crash at any step of a publish or a deletion is made good by the next pass or the next start.
- Positive: a disk that is mounted late, or full for an hour, needs no hand.
- Negative: a site that is deleted with a command keeps its name for up to a minute.
- Negative: an upload is one file and one request. Many small files are many requests; archives come with #52.
- Negative: there is no way to send files from the host without the API. The storage belongs to the running app, so a command could only talk to it as the API does: that is the
  command-line client (H-13).
- Negative: a file that is replaced near the limit is refused although it would fit afterwards.
- Negative: a backup that makes hard links inside the store makes files in it look planted, and the store refuses to publish them. Back up by copying, or from a snapshot.
- An operator who wants an empty store although the database knows sites (the files are lost) deletes these sites first: `stuffcloud-app site delete <id>`. The new
  directory then has to be handed over (second addendum, #503).

## Open points

- Part 3 of #49: the files of a deleted account in the export, and the traces in the database file after the last one is gone.
  *Done with [ADR 0058](0058-the-copy-of-an-account-has-the-files-of-its-sites.md).*
- [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50): limits for one account, the usage in the web app, limits of anonymous sites.
- [#58](https://github.com/Mozra-the-great/stuffcloud/issues/58): the pages for owners. They ask `GET /api/v1/hosting` what is possible.
- Sites that only the store knows, after a restored database, are left to the operator. Nothing lists them yet.

## Alternatives considered

- **Refusing to start without the store**: the log-in, the tools and the way to take a site offline would be gone with a disk.
- **`PUT` of the whole site as one document**: an upload of 200 MB as one request that cannot be repeated in parts.
- **Counting after the upload**: two uploads at once pass the limit together, and a disk can be filled before anybody counts.
- **Locking a site during an upload**: 5 000 small files one after the other take minutes; uploads into one version may run at once.
- **Sending the end of a site with `PUT`**: a repeated `PUT` of "7 days" would extend it each time.
- **An own permission area for the sites of others**: whoever manages zones already sees the names in them and can switch a zone off.

## Links

- SPEC sections 8.2, 8.4, 10 and 11; [hosting.md](../security/hosting.md) HT-06 to HT-08, HT-12, HT-15; ADR 0047 to 0050, 0053, 0055, 0056

## Addendum: what one account can take from the others (2026-12-25, #503)

The review of [#500](https://github.com/Mozra-the-great/stuffcloud/pull/500) found ways to fill the disk or to keep the app busy within the limits
of decisions 5 and 6. The numbers below are proposals; the owner has not confirmed them.

1. **Every file and every directory counts 4 096 bytes on top of its content** in the storage of an account. An empty file took nothing, so an account could make
   100 sites with 5 000 files each, and with new versions twice that, for free. The database counts bytes, files and directories as before, and the sum is made where it is
   needed: no migration, and another number changes one constant. The size of *one* site stays the size of its content. An upload reserves its size, itself and the directories
   of its path. `GET /api/v1/hosting` has `storage_bytes`, `storage_used_bytes` and `entry_bytes`, and the refusal says how much is used and how large a file still fits.
   An account that is above the limit because of this keeps everything and cannot add to it.
2. **Some of the disk stays free**: `STUFFCLOUD_SITES_RESERVE_MB`, 1 000 by default, 0 turns it off. It describes a disk, so it is a variable of the deployment and
   no setting. What needs room, an upload and a new version, is answered with `503` (`storage-unavailable`) when it would not leave that much, together with the uploads that
   run. For each 16 KiB of the reserve one more file must be possible (inodes). Publishing is a rename, so it goes on, as does all that deletes. A disk that
   cannot be asked has no room; one that does not know its numbers (all zero, as some with FUSE say) stops nobody. The log has the reserve at the start. Data that an upload has already written counts twice until it ends, so the refusal comes rather early than late.
3. **Changes of sites have a pace for each account, and files have one of their own.** 300 changes at once (create, change, extend, put online, start or publish a version), then 2 a minute; 90 000
   files sent or removed at once, then 10 a second. Refused and dry runs count too, because they cost the same work. The pace for new sites (20, then one a minute) stays.
   **Taking a site offline, deleting it and dropping a version have no pace.** Otherwise somebody with a stolen token could keep the account busy, and the owner could
   not take a phishing page offline. Repeated, they change nothing and write no line into the audit log, and what they undo has a pace, so the log cannot be filled with them. For the
   same reason files do not share the pace of the changes. Admins who act on the sites of others have none: they clean up.
4. **A pass of the task that deletes files ends at the entry that was the newest when it began.** Whoever deletes sites all the time kept it from everything else it does.
5. **An upload needs 8 KiB a second on average** after its first minute. Until now a byte every 29 seconds kept a place for an hour. Only the time in which the app waits for
   the client counts, so a slow disk is nobody's fault. A slow line that sends four files at once needs 32 KiB a second; the answer (`503`, `timeout`) says to send fewer at once.
6. **`Full` always means that nothing has changed.** When the disk fills up after the file was put in its place, the store reports `Io`, and the reservation stays as after every error of the
   disk (addendum of ADR 0048).
7. **Errors that a client causes are no errors in the log.** A name that collides or a limit is noted at level `debug`. Other errors have one line a minute for each kind, so
   one kind does not hide another.
8. **The store cuts the page of a list** and does not collect 100 000 names for 200 of them.
9. **The directories of the sites, the routes and the data must not overlap**, each with each. A site inside the directory of the routes could decide what is served.

**Not solved:**

- Many accounts together can still take all 32 places for uploads, each for a minute at a time.
- An upload holds the room it announced until it ends, at 8 KiB a second for up to an hour. One account can hold four times `site_megabytes`, and eight accounts all 32 places: 6.4 GB with the
  defaults. While the disk has less than that above the reserve, others get `503`.
- The file system can run out of files (inodes) before it runs out of bytes. An entry counts 4 096 bytes, but ext4 has one inode for each 16 KiB by default: an account with 5 GB can have 1.2 million
  entries, the inodes of a disk of 20 GB. The reserve keeps some of them (61 000 with 1 000 MB), so the database goes on, but nobody can upload any more.
- An account at its limit cannot upload a smaller version of a site, because the version that is online counts until it is replaced. Letting that through would let every account use twice its limit. The way
  out is to drop another version, to delete a site, or an admin who raises the limit for a while. The answer says so.

What to set for an open sign-up (#62): a disk of its own for the sites, with more than 32 times `site_megabytes` free above the reserve; a file system that makes inodes as needed (Btrfs, XFS), or
ext4 made with `-i 4096`; and smaller `storage_megabytes`, `site_files`, `site_folders` and `sites_per_account`, so that the expected number of accounts fits.

Alternatives:

- **Counting blocks as the file system does** (`st_blocks`): the number would differ between two disks, and nobody could tell in advance whether a site fits.
- **A smaller limit of files for each account**: one more number to explain, and somebody with one large documentation would hit it first.
- **One pace for files and changes**: a file every 100 ms would leave nothing for a change, so an account that is busy could never change a site again.
- **The reserve as a setting of the API**: an admin in the browser does not know the disk, and could fill the one that has the database.

## Addendum: which directory belongs to which database (2026-12-25, #503)

This replaces the last paragraph of decision 10 about a store without sites. That check looked only at published sites with files. When an account with the only
site had just been deleted, or when there were nothing but new versions, an empty directory was taken for the store: the deletions that waited were noted
as done, although the files were still on the disk that was not mounted, and the versions were dropped.

1. **The database and the store have the same id**: 16 random bytes, in `instance_state` (`site_store_id`) and in `.work/store-id`. When the database has one, only a directory with the
   same one is used. A directory without an id is refused too, **also an empty one**, because that is what the place of a disk looks like that is not mounted.
2. **While the database has none** (after an update, with a new instance, or after a backup from before the ids) the files speak for the store: at least half of the published sites and of the versions that are not online
   yet have to be there. When the database expects nothing, an empty directory is taken unless files wait to be deleted. One with files is taken only when it has no id and
   everything in it waits to be deleted: anything else is the store of a database that was lost, or no store at all, and a publish would replace what lies there. Then both get the id. So an update needs no hand, and neither does an older database that is restored with its store.
3. **In the run in which they meet nothing unknown is deleted.** The next start does that as before.
4. **The database knows the new id before the directory has it** (`site_store_id_next`), and takes it for its own only afterwards. A directory with exactly this id is the right one, so a crash or a failed write
   between the steps never needs the operator, also when the files of a site that was just deleted are all there is.
5. **The operator says it on the disk itself.** An empty file `.work/hand-over` in the directory means: this database takes this directory as it is. Both get a *new* id, so neither the instance it
   came from nor an older directory fits any more, and the file is gone afterwards. The app looks every minute, so no restart is needed. The log names the file whenever it
   refuses a directory. Only a regular file counts; a directory of that name is logged and changes nothing. It is asked only when the ids differ. In a directory with the right id the file is not needed, so it is
   removed with a warning: left there, it would open the directory to any other database. While rule 6 refuses the directory it stays, and the log says that it does not count yet.
6. **The old check stays**: a store without any site is not used while the database knows sites with files, whatever the ids say. When the files are lost, the operator deletes these sites first.
7. **A row that cannot be read stops nobody else.** An admin (and `stuffcloud-app site delete`) can delete such a site, and its files go with it. Its owner can delete the account, and
   gets a copy without this site that says so (`unreadable_sites`). Every pass that leaves such a row alone logs its id. A zone that cannot be read is left out of
   `GET /api/v1/hosting` and logged.
8. **An interrupted publish is logged before the start gives up**: when something foreign stands in the place of the only site, the store looks empty, and the line that names the reason did not appear.

9. **A second name for `.work/store-id` is no error**, because a backup made of hard links (`cp -al`, `rsnapshot`) gives it one. The file is never changed in place, so a new id does not reach the copy.
   Content with a second name is still refused.
10. **At the start the trash goes first**, before anything is made: on a full disk that is what gives room. A disk so full that the swap of two directories cannot be tried is no reason not to
   start; until the next start a publish then takes two steps (ADR 0048).

Alternatives for 5:

- **A variable of the deployment**: it stays set, and accepts the empty place of a disk at the next restart.
- **A command of the host or a route of the API**: both would change the database, so they say "take any directory" and not "take this one". While the disk is away they
  would accept its empty place. The host commands also never open the store (decision 2). So this is a step on the disk, like the other repairs of SPEC 11, and no action of the API.
- **Copying the id by hand**: works as well, but the database it was copied from would still fit too.

## Addendum: the pace of files and large archives (2026-12-26, #544)

The pace of number 3 of the first addendum of 2026-12-25 (90 000 files at once, then 10 a second) counted every file of an archive and ended the archive in the middle when nothing was left. The quotas let a site have 100 000
files. So the largest archives never went through on a fast disk, and any other one could end after minutes, with a `Retry-After` of one second that did not help.

What it protects is the disk: every file and every directory is a write that has to reach the disk before the next one. Measured on ext4 in a virtual disk (create, sync, rename; make, sync the parent), 5 000 of each:

| | In a second | Writes to the disk |
|---|---|---|
| Files of one byte | 84 | 3 |
| Directories | 84 to 88 | 2 |

The app itself wrote 38 to 55 entries a second there, so 10 a second are a fifth to a quarter of such a disk. **A directory costs as much as a file, and was not counted.** 162 files can have 5 000 directories, so only the pace of changes held whoever
sent such archives again and again: 1.5 million directories at once and then 14 million a day, where files ended at 0.86 million a day.

1. **An archive begins when the account could send one file, and the pace never ends it.** What comes out of it is counted as it comes, also beyond the 90 000. Until that is made up for, at 10 a second, the account begins no archive and sends or removes no file.
2. **So 10 a second hold over any longer time** for files, archives and texts. In a time of `t` seconds an account makes at most 90 000 + 10 `t` files and directories, and once the overdraft: what its archives that run at the same time have in them, and the
   texts that the pace of changes lets through at once. That comes once and not with each archive, because none begins before the last is made up for. A property test says so for the rule. Not counted are the few directories that the store
   has for itself (one for each version), and what goes when something is deleted. What comes through the edit links of its texts is not in this bound, see number 6.
3. **What was made counts for good**: an archive that fails, breaks off or is dropped is not given back, because the disk has done the work. One that is refused before its first file counts nothing, and neither does a dry run.
4. **Directories count like files**, in archives and with single files. Only those that are made count: a file in a directory that is there is one.
5. **The files of a text count, and a text never waits for them.** A change of a text writes 52 files and directories with the default limits and 202 at most: its files, its page and one directory. The pace of changes lets 300 through at once and then 2 a minute, which are
   less than 7 files a second, so what has to be made up for shrinks all the same. A page that the app writes again by itself after an update does not count.
6. **What comes through edit links does not count for the account** ([ADR 0069](0069-edit-links-of-texts.md)): nobody with a link makes the owner wait for a file or an archive. **The bound of the links of one account comes from their pace of changes alone**: 300 changes at once and then 2 a minute, for all its links
   together, with 202 files and directories each at most. That is 60 600 at once and then 6.7 a second (404 a minute, 0.58 million a day), always below the 90 000 and the 10 a second of the pace of files, so counting them for themselves would never refuse anything. A test compares the numbers.
   **An account and its links together** make at most 90 000 + 10 `t` and once the overdraft, plus 60 600 + 6.7 `t`: over a longer time 16.7 a second instead of 10. That is the price of links that cannot hold up their owner.
7. **The rule has no number from the settings.** It needs no guess how much an archive will have, and a quota that changes while one is unpacked changes nothing. Only the end of the overdraft comes from the largest numbers that an admin can set: 4 archives at once with 100 000 files and
   100 000 directories each, the folder around everything in each, and 300 of the largest texts, 860 604 together. A test compares it with them. What is beyond it would be forgotten.
8. **The pace of files goes by a clock that only passes** (`Clock::steady_millis`) and not by the time of the day. With that one, a clock that is set back by hours would let an account wait for a day ([#337](https://github.com/Mozra-the-great/stuffcloud/issues/337)
   was the same with waits of a second). It stands still while the machine is suspended, so a `Retry-After` can be too short then, but nothing gets through that should not. The other paces have short waits and stay as they are.
9. **The refusal comes before anything of the archive is read**, for a dry run too, and `Retry-After` is the time after which the archive begins, not the time to the next file of it.
   It does not count as a change of a site, so whoever asks again and again can still publish. The same holds when there is no place for the archive.

| Archives one after the other, each version dropped | Before | Now |
|---|---|---|
| 5 000 files, 500 directories | 18, the 19th ends in the middle | 17, then one in 9 minutes |
| 5 000 files, 5 000 directories (the most by default) | 18 | 10, then one in 17 minutes |
| 200 files, 5 000 directories | 300 (pace of changes), then 2 a minute | 18, then one in 9 minutes |
| 100 000 files | none on a fast disk | 1; the next after 17 minutes at most, then one in 2 hours 47 minutes |
| 100 000 files, 100 000 directories (the most there can be) | none on a fast disk | 1; the next after 3 hours, then one in 5 hours 33 minutes |

Consequences:

- Positive: which archive goes through no longer depends on how fast the disk is.
- Negative: after a very large archive the account cannot change a single file for hours. It can publish, take offline, delete, drop versions and edit texts. Such sites need an admin who has raised the quotas twentyfold.
- Negative: the paces are in memory. A restart forgets them, as before.
- Negative: **what has to be made up for outlives the token that caused it.** When somebody sent archives with a stolen token, the account waits for its next file also after the token is revoked, up to a day at the worst. Only a restart of the app clears it. Publishing,
  taking offline, deleting and texts go on.
- Negative: the table of the paces has 50 000 accounts. When all of them are busy at the same time, the others share one pace, and one large archive among them makes all of these wait.
- Negative: the directories of a single file are counted when it is stored, because nobody knows before which of them are there. So four uploads at once can go beyond the 90 000 by 31 directories each, 124 in all. They are made up for like the rest.
- **Not solved:** an upload ends after an hour in all, and the time of the disk counts. At 40 files a second no archive with more than about 150 000 files and directories goes through, whatever the pace says.

Alternatives:

- **A burst that follows the quota** (`site_files` of the account): the number has to be read with every file, a lower quota would end an archive that runs, and an archive that finds half of the burst used still ends in the middle.
- **Reserving the most that a site can have at the start, and giving back the rest**: an archive of ten files would keep the account from everything else for as long as it takes, up to an hour.
- **No pace for archives, only that of the changes**: two archives a minute with 10 000 entries are 330 a second, for days.
- **A second pace, for archives only**: whoever wants to write much would use both.
- **Edit links in the pace of the account**: whoever has a link could make the owner wait for the next file, and ADR 0069 has it the other way round everywhere else.
