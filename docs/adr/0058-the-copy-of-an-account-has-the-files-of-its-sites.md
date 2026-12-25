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
4. **A copy is whole when the transfer ended well and `account.json` is in it.** After an error the app never finishes an archive, and ends the connection without the regular end
   of the answer. The web page saves nothing then. That the archive cannot be opened is no proof: its directory is missing, but nothing is compressed, so a program that searches for a
   directory can find that of a ZIP file among the content of a site.
5. **What is known to be missing is said, and the rest is sent.** One site must not stop the copy of all the others, so before the first byte of a site is sent the copy goes on without it for each of
   these reasons: hosting is off, the store is not open, the files are lost, they cannot be listed (a disk error, or a link that a backup left in the store), a version is going online and does
   not finish within 20 looks in about 5 seconds, or the site changes at each of these looks (`unreadable`), or the limits of decision 7. The document says it, and so does the comment of the archive. Its first line has the reasons for programs
   (`left_out: lost, busy`); the page reads it and says what helps: waiting, or the operator. The log says that it happened, without a name. An error inside a file still ends the copy: its entry has begun.
6. **Every file is checked before it is sent**: it is opened first, and then the database has to say that the session is still there, the site is still the
   one of this account, and it has not changed. So nobody gets a file of the next owner of a name.
   A site that changes before its first file is looked at again. One that changes in the middle breaks the copy off: a mixture of two versions is not a copy.
   New files in a draft do not count as a change.
   **The copy ends with its session**: the same row of the same account, which is not disabled, within both timeouts. That is asked before each file, within a file after every 4 MiB or 5 seconds, and before
   each piece of the document. So a logout, "log out everywhere", a reset of the password, disabling and deleting the account end it. A step-up in another tab does not: it only gives the session another token.
   **A copy is no use of the session.** Its last use stays the last request of the person, so a copy also ends after the idle timeout (8 hours unless the operator changes it) when they do nothing else, and at the latest with the longest time
   of the session (7 days). Keeping a session alive by a download that nobody watches would weaken the timeout. The page and [ACCOUNT-DATA.md](../ACCOUNT-DATA.md) say it.
7. **Limits**, because a copy reads everything an account has. Not settings.
   - **Places**: 16 copies with files at once, 1 for an account. More get `429`. The place belongs to the work, like those of ADR 0057. They count as copies as well (ADR 0045: five in a row, then slower).
   - **Speed**: a copy ends when the client takes nothing for 30 seconds, or when it is slower than 64 KiB a second on average after the first 5 minutes. Only the time that the copy waited for the client counts, not what the disk and the database needed.
   - **Memory**: what grows is the directory of the archive, and the list of the files that are being sent. The directory of one copy has 32 MiB at most, about 200 000 files; that depends on the account alone, so the reason is `too_many`, and the operator has to help.
     All copies together have 128 MiB for both. What is counted is what is reserved, not what is filled, and the room is made in one step, because a list that grows by itself can take twice the memory it needs.
     The store hands over a list before it can be counted, so for a moment there is one more list for each copy.
   - **Nothing left of the shared memory** is a reason of its own, `busy`, and no `429`. How much a copy needs is known only when its sites are listed, after the status is sent, and reserving the most for each before the start would allow 4 again. `busy`
     says that another copy later can have the files, which `too_many` must not promise.
   - **No longest time, and no higher speed while all places are taken.** Somebody with 5 GB on a slow line needs hours for what is their right, and a limit in time would refuse them exactly that. With one place for an account it takes 16 accounts to
     block the others, each with gigabytes of files and a transfer that never stops; each copy ends with its session, so not even they hold a place for ever without signing in again. What is blocked is the copy with files only: the document alone needs no place.
     The operator sees it, because every copy is in the audit log, and can disable the accounts, which ends their copies.
8. **A writer of our own** in `crates/core/src/zip.rs`: nothing is compressed, no I/O, checked by a strict reader of our own, by properties and by the `zipfile` of Python.
9. **The command on the host gives the document only** and says that the files are missing: commands never open the store (ADR 0057). The operator has the directory of the
   sites on the same machine.
10. **The names of deleted sites leave the file of the database after their files.** The clean-up of ADR 0045 comes ten minutes after the deletion of the account, but the name of a site is needed until its files
    are gone. When a note about an ownerless site is removed, also that of a held name, whether its time is over or an admin releases it, it counts as another deletion, and the same clean-up follows.
11. **The deletion of an account wakes the store keeper**, which else comes once a minute.

## Consequences

- Positive: a person can take everything along, and a program can read the archive while it comes.
- Positive: no second copy on the disk, and memory that does not grow with the size of the files.
- Negative: somebody who publishes a site while its files are sent starts the copy again.
- Negative: a copy that broke off starts from the beginning. It cannot be resumed.
- Negative: the database and the store belong together. When the operator restores an older database next to a newer store, a name can lead to the files of whoever has the site now, and the copy of the former owner has them:
  both have to be restored from the same moment (SPEC section 11).
- Negative: the web page collects the archive as a blob before it saves it, because only then it knows that it is whole. The browser puts large ones on its disk.
- Negative: the archive is as large as the files. Pages and scripts would shrink, pictures would not.
- Negative: while hosting is switched off, nobody deletes files. Those of deleted accounts stay until it is on again, or the operator deletes the directory
  (`stuffcloud_site_removals_waiting` counts them). *Since #527 such an account is not deleted: [ADR 0045](0045-export-and-deletion-of-an-account.md), last addendum.*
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
