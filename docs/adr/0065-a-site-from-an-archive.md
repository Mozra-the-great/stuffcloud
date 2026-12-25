# ADR 0065: A site from an archive

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#52](https://github.com/Mozra-the-great/stuffcloud/issues/52). The owner decided on 2026-12-25 which hidden files are left out
  (decision 6), that only an archive needs an `index.html` (decision 5), that three numbers of decision 8 become settings later, and that names with backslashes stay refused
- Builds on [ADR 0048](0048-files-of-hosted-sites.md), [ADR 0056](0056-the-life-of-a-site.md) and [ADR 0057](0057-hosting-in-the-running-app.md)

## Context

- A site is a folder. Until now a client sends it file by file, one request for each. Build tools, `curl` and people have it as one file: a ZIP archive.
- An archive is the most hostile input that hosting takes. Its records can lie about names, sizes and places, one byte of it can become a thousand, and two
  programs can read two different sets of files out of the same bytes.
- `app` has little memory, and its async workers must not unpack. A site can have gigabytes.

## Decision

1. **One route**: `POST /api/v1/sites/{domain}/{name}/archive` makes a new version with the content of an archive. The body is the archive, as `application/zip`. It is what
   `POST .../versions` and one `PUT` for each file do, in one step: `If-Match`, `?dry_run=true` (reads and checks everything, stores nothing), the paces of
   changes and of files, the places and the least speed of uploads are the same, and so is the permission (`sites:write` of an account). It does not publish.
2. **All or nothing.** The version exists from the first byte on, in a stage of its own, `receiving`: nobody changes or publishes it, but its owner can drop it, which is
   also how a client cancels. When the archive is refused or breaks off, the version is gone, with every file and with the room it took. A mark in the database
   (`site_archive:<draft>` in `instance_state`) says which versions are in this stage, so the next start drops those that a crash left. What is published is never touched.
3. **Read once, from the front, while it arrives.** Nothing of the archive itself is stored. A piece of 64 KiB comes in, at most about 128 KiB come out, and the store takes them before the next. The
   list of names is what grows, and the number of entries has a limit. Unpacking runs on the threads for blocking work.
4. **A strict reader of our own** (`crates/core/src/unzip.rs`), with `miniz_oxide` for DEFLATE and nothing else. It takes an archive only when there is one way to read it:
   - The entries begin at the first byte and follow each other without a gap. Then comes the directory, then one end, then nothing. So nothing hides before, between or after them, and no two entries overlap.
   - The directory has to say the same as the entries, in the same order: name, method, checksum, sizes, place. The same holds for the numbers after the content (data descriptors) and for ZIP64.
   - Most programs look for the end first, and not all in the same place: the last mark of an end or the first near the end of the file, a ZIP64 locator only when the end asks for it, whenever it lies 20 bytes before
     the end, or wherever it is. Comments, extra fields, lengths and files can hold such a mark. So a scan that knows nothing of records (`crates/core/src/unzip/marks.rs`) sees every byte, and in
     the last 128 KiB there may be no mark of an end, a ZIP64 end or a locator but those that were read: none at all from the directory on, and none in the files that leads to a directory or a ZIP64 end. An archive
     among the files has these marks too, but its numbers count from its own first byte and lead to nothing, so it may be there.
     A fuzz target reads every archive that is taken in the ways of these programs, and a test compares with the `zipfile` of Python (`tests/serving/test_hosting.py`).
   - Stored and DEFLATE only. No encryption, no patches, no parts on several disks. A stored entry has to say its size first.
   - No links, devices, pipes or sockets, by the Unix mode and by the extra fields of Info-ZIP and PKWARE. A directory by its mode or its MS-DOS attribute has a name that ends in `/`. No second name (`0x7075`) that differs from the first.
   - Content that refers to before its own first byte is damaged.
   - Names are UTF-8, whether the flag for it (bit 11) is set or not; anything else refuses the archive. Without the flag the format means the code page 437, and some programs show such a name with other letters. The files and their contents are the
     same. Many programs write UTF-8 and forget the flag, and a name in another code page is nearly never valid UTF-8 by chance.
   - Sizes and checksums are compared with what really came out. No number of the archive reserves memory or room.
5. **Every name is a `SafeRelPath`** with a type that a site can have. Absolute names, `..`, backslashes, hidden files and so on refuse the whole archive, as do two files with one path and names that
   collide when upper and lower case are the same. Nothing is renamed or skipped, because a site with silent changes is worse than an answer that names the entry (`entry` in the problem document). An archive in the archive is a file like any other.
   **An archive needs an `index.html` at the top.** It is a whole site, so a missing page is nearly always an archive of the wrong folder. A version of single files needs none, and one that came from an archive counts as such from its first
   change on: nobody looks at the publish where the files came from. There is no generated list of files: it would show what somebody did not mean to show.
   **One folder around everything** is taken away when it has the `index.html`, because that is what "compress folder" makes. The answer names it (`folder`).
6. **What nobody wants on a site is left out**, and the answer says how many files and names the first 20 (`left_out`). That is the rubbish of the systems (`__MACOSX/`, `.DS_Store`, names that begin with `._`, `Thumbs.db`, `desktop.ini`),
   and three files that are there for programs: `.nojekyll`, `.gitkeep` and `.gitignore`, with exactly these names, in any folder. A folder with one of these names is no such file.
   Their paths have to be safe all the same, and they are unpacked, checked and counted. They do not decide whether there is one folder around everything: `.nojekyll` next to `garden/` leaves `garden/` the only one. Every other hidden
   name refuses the archive: `.env` or `.git/` in it is a mistake its owner should hear about.
7. **Room is reserved by what comes out**, up to 8 MB, 256 files and 256 directories ahead so that not every file asks the database, exactly when that does not fit, and settled in the end. A site or an account that would have too much ends the archive in the middle.
8. **Limits.** Constants for now. How much may come out, and how many archives at once and for an account (`ARCHIVE_LIMITS` in `crates/app/src/hosting.rs`), become settings of the admin with fixed upper bounds, in a change of its own.
   - After the first 16 MB at most 100 times the bytes that came in. DEFLATE reaches about 1 000; pages and scripts stay below 20.
   - After the first 65 536 blocks of DEFLATE at least 64 bytes for each block, over the whole archive; the last block of an entry does not count. Inside a block the work is as much as what goes in and comes out, but a block can be empty, so
     an archive of empty blocks took the server minutes and gave nothing. Programs make blocks of some thousand bytes. Who flushes after each piece makes two of them, which is fine from pieces of 128 bytes on, and below that for the first 32 768.
     A limit on the packed bytes would be weaker: content that packs well pays for any number of empty blocks.
   - No loop depends on one condition to end: a step of the reader does one thing, and the archive is refused when more than eight steps in a row neither read nor unpack anything.
   - Entries: twice the files and directories that a site can have, and 16. Names: 16 MiB together. What is left out: as many bytes as a site.
   - The archive itself: twice the size of a site and 16 MiB, by `Content-Length`, before anything is read.
   - 8 archives at once, 1 for an account, and each is one of the uploads as well.
9. **On the host** `stuffcloud-app site check-archive <file>` says what the route would say, with the limits that every account has. It does not upload: commands never open the store (ADR 0057, decision 2). From the host as from anywhere, `curl` with a token sends an archive.
10. **No TAR and no TAR.GZ.** A TAR reader would be a second parser of hostile input with more dialects than ZIP: pax headers, the long names and the sparse files of GNU, base-256 numbers, links as normal entries. gzip adds a third. Whoever builds with `tar` can
    write a ZIP too (`zip -r`, `python -m zipfile`, `bsdtar --format zip`). The route takes the type from `Content-Type`, so TAR can come later without a change for anybody.
11. **Failed archives are not in the audit log**, like single files that are refused. The publish is.

## Consequences

- Positive: one request for a site, from a script, a build or the page, and an answer that says which entry is wrong.
- Positive: the memory of an archive does not depend on its size (`crates/app/tests/archive_memory.rs`).
- Positive: a copy of an account (ADR 0058) and what Info-ZIP, 7-Zip, Python, macOS and Windows make can be read.
- Negative: archives that other programs open are refused: with something before the first entry (self-extracting ones), with deleted entries still inside, with backslashes in the names (`Compress-Archive` of Windows PowerShell 5.1), with entries in another order than the directory.
- Negative: some honest archives are refused, because something in the last 128 KiB happens to look like an end that leads somewhere:
  - with archives in it that are stored and not compressed: 6 of 3 000 with 5 small ones, about 4 % with 100 very small ones, whose places are small numbers and so meet a line of another one. Info-ZIP stores them by default. None was refused when the outer archive
    compresses them, and that is what the message advises.
  - by chance, as with the bytes of pictures or the checksums in the directory: about one in some ten thousand of the archives that fill these 128 KiB.
  - A count of the lines behind the place would refuse fewer: the end counts only when there are as many as it says. It is not done, because it believes the end: one that says five entries and the size of one line would pass, and a
    program that goes by one of the two numbers would still read there. The bytes of those lines are gone when the end comes, so they cannot be read again.
- Negative: an archive with exactly 65 535 entries, which Python writes without a ZIP64 end, is refused. In the end that number means that the real one is in the ZIP64 end. The limits of an account do not reach it unless the admin raises them.
- Negative: an archive that breaks off starts from the beginning.
- Negative: about 1 000 lines of our own that read hostile input. A corpus, properties, a fuzz target and mutation tests hold them.

## Open points

- The three limits of decision 8 as settings.

## Addendum: the page (2026-12-25)

`/account/upload` makes a folder, files or an archive the new version of an own site. The part for one site (`src/account/upload/SiteUpload.svelte`) knows nothing of its page, so the way to a new site ([#58](https://github.com/Mozra-the-great/stuffcloud/issues/58)) can take it in. Sites that are a text are not offered: they take no files ([ADR 0067](0067-texts-as-sites.md)).

1. **A folder is packed in the browser, in a worker, and always with DEFLATE.** Every file goes through as a stream and what comes out goes into blobs, so the memory of the page depends on neither its size nor that of the site: 600 MB in three files took 160 to 185 MB
   in Chromium. Pictures are packed too, although that saves nothing: nothing in the archive is then stored as it is (see the refusals above), and a file that changes on the disk while the archive is sent does no harm.
2. **The page never sends or publishes again by itself.** After a lost answer or a cancelled upload it reads the site. There is one new version at most, and while there is one no other is taken. The one it finds is shown with its size and number of files:
   it can be the one that was sent, or one that a program made at the same moment, and only the person knows. They publish it or throw it away. Publishing names the version and the state of the site that the page shows (`If-Match`).
3. **Publishing is a step of its own**, after the page has shown what the site gets and which files were left out. So the page has no dry run: it would send the whole archive twice to say what the first time says too, and the first time puts nothing online.
4. **What is seen from names and sizes is said before anything is packed**: no `index.html`, names that begin with a dot, too many files, too much content. These are no second set of rules, the server checks everything again, and a test compares the names that are left out.
5. **`archive-refused` has a `reason`**, one of ten words. `detail` is an English sentence for one of about thirty causes, and the page has a text in both languages for each thing that there is to do about it. A client shows a text of its own for a word that it does not know.
6. **The archive is sent with an `XMLHttpRequest`** behind the generated client. `fetch` cannot say how much has gone, and a body as a stream has no length, which the server wants to know first.

## Alternatives considered

- **The crate `zip`** (9.10): it needs `Seek`, so the archive would have to be stored first, which takes room that nobody counts. It reads from the end, takes archives with gaps, prefixes and duplicates, and
  has nine advisories in the RustSec database on 2026-12-24 (path traversal, links, bombs). Its defaults bring AES, bzip2, LZMA, PPMd and zstd along.
- **`async_zip`, `rc-zip`**: no advisories, but every rule of decision 4 would still be ours, on top of a reader that is made to be lenient.
- **`flate2`**: a layer over the same `miniz_oxide` by default, with other backends in C.
- **The library `tar`**: four advisories on the same day.
- **Storing the archive first**: simpler to read, but it needs the room twice and a place that is cleaned up, and nothing could be refused before the last byte.
- **Keeping what was unpacked until the fault**: a client could go on with the rest, but a version with half of an archive looks like a whole one.
- **Leaving out what is not allowed**: the site would lack files, and nobody would know why.
- **Publishing in the same request**: one step less for scripts, but a version could go online that nobody looked at, and the answer would have to say two things.

## Links

- SPEC sections 8.1, 10.5 and 14; [hosting.md](../security/hosting.md) HT-07, HT-08
