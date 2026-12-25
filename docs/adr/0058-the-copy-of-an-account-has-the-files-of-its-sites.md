# ADR 0058: The copy of an account has the files of its sites

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#49](https://github.com/Mozra-the-great/stuffcloud/issues/49), part 3. The owner has not confirmed the numbers of
  decision 7 yet
- Extends [ADR 0045](0045-export-and-deletion-of-an-account.md); fills the open points "part 3" of [ADR 0056](0056-the-life-of-a-site.md) and
  [ADR 0057](0057-hosting-in-the-running-app.md)

## Context

- ADR 0045 gives a person everything that is stored about them as one JSON document, sent while it is read. Since part 2 the files of their
  sites are stored too, up to several gigabytes.
- Files change while they are read, a disk can fail in the middle, and the name of a site can belong to somebody else a moment later.
- The status `200` is sent before the first file is read. After that the only way to say "this went wrong" is how the answer ends.

## Decision

1. **The same route, with `?files=true`**: `POST /api/v1/account/export` answers with a ZIP archive then, and with the JSON document as before
   without it. What comes depends on the request only, never on whether hosting is on. Programs that read the document keep working.
2. **In the archive** are `sites/<address>/published/...`, `sites/<address>/draft/...` and `account.json`. The address is unique, so nothing collides, and the
   paths of the files are `SafeRelPath`, so nothing leaves the folder. An address whose first label is a device name of Windows (`con`)
   gets a `_` in front.
3. **The document comes last.** So it says what really is in the archive: for each version the folder, or why it is left out.
   `site_files` says it in one sentence for all.
4. **A broken copy never looks complete.** The directory of a ZIP archive is at its end, so an archive that breaks off cannot be opened. The app never
   finishes one after an error, and ends the connection without the regular end of the answer. The web page saves nothing then.
5. **What is known to be missing is said, and the rest is sent**: hosting is off, the store is not open, the files of a version are lost, or the version is
   too large for decision 7. The document says it, and so does the comment of the archive, which the page reads to tell the person.
6. **Every file is checked before it is sent**: it is opened first, and then the database has to say that the credential of the request still counts, the site is still the
   one of this account, and it has not changed. So nobody gets a file of the next owner of a name, and a copy ends with the session or the account.
   A site that changes before its first file is looked at again. One that changes in the middle breaks the copy off: a mixture of two versions is not a copy.
   New files in a draft do not count as a change.
7. **Limits**, because a copy reads everything an account has: 4 copies with files at once, 1 for an account; it ends when the client takes nothing for 30 seconds, or
   when it is slower than 64 KiB a second on average after the first 5 minutes. More at once get `429`. They count as copies as well (ADR 0045: five in a row, then slower).
   The place belongs to the work, like those of ADR 0057. The directory of the archive is the one thing that grows in memory: 64 MiB at most, about 400 000 files.
   Not settings.
8. **A writer of our own** in `crates/core/src/zip.rs`: nothing is compressed, no I/O, checked by a strict reader of our own, by properties and by the `zipfile` of Python.
9. **The command on the host gives the document only** and says that the files are missing: commands never open the store (ADR 0057). The operator has the directory of the
   sites on the same machine.
10. **The names of deleted sites leave the file of the database after their files.** The clean-up of ADR 0045 comes ten minutes after the deletion of the account, but the name of a site is needed until its files
    are gone. When the last note about an ownerless site is removed, also that of a held name, it counts as another deletion, and the same clean-up follows.
11. **The deletion of an account wakes the store keeper**, which else comes once a minute.

## Consequences

- Positive: a person can take everything along, and a program can read the archive while it comes.
- Positive: no second copy on the disk, and memory that does not grow with the size of the files.
- Negative: somebody who publishes while the copy is made starts it again.
- Negative: a copy that broke off starts from the beginning. It cannot be resumed.
- Negative: the web page collects the archive as a blob before it saves it, because only then it knows that it is whole. The browser puts large ones on its disk.
- Negative: the archive is as large as the files. Pages and scripts would shrink, pictures would not.
- Negative: while hosting is switched off, nobody deletes files. Those of deleted accounts stay until it is on again, or the operator deletes the directory
  (`stuffcloud_site_removals_waiting` counts them).
- Negative: an ownerless site can be an anonymous one too (#54). Its removal then causes a clean-up that would not be needed, at most one an hour.

## Open points

- [#50](https://github.com/Mozra-the-great/stuffcloud/issues/50) can ask whether operators need to change the limits of decision 7.
- The command-line client (H-13) can save the archive with a progress bar.

## Alternatives considered

- **A ZIP always**: breaks whoever reads the document today, and the command on the host has no files.
- **A library**: `zip` writes to something that can seek, or needs its streaming mode, and brings compression and encryption along that must be licensed and
  updated. `async_zip` and the like bring a second set of I/O traits. What is needed is a few records with fixed fields.
- **"Stored" entries with the size behind the content**: allowed on paper, but a reader that does not seek cannot find the end of such an entry. The writer uses
  DEFLATE with blocks that are not compressed: they carry their length and an end.
- **The checksum before the content**: every file would be read twice, and could change in between.
- **The document first**: it would promise files that then cannot be read.
- **`tar.gz`**: Windows has no way to open it for most people, and an archive that breaks off opens in part, so it looks complete.
- **Leaving a file out when the disk fails in the middle**: the entry has begun and cannot be taken back.
- **A snapshot of the store**: files are never changed in place, but a version goes away when it is replaced. Keeping it for a slow client would hold storage that
  nobody counts.

## Links

- SPEC sections 8 and 10; [ACCOUNT-DATA.md](../ACCOUNT-DATA.md); [hosting.md](../security/hosting.md) HT-06, HT-07, HT-15
