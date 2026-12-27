# ADR 0074: A text that can be read once: `edge` notes it with an empty file, and Caddy sends the page only then

- Status: Accepted
- Date: 2026-12-26
- Decided in: issue [#53](https://github.com/Mozra-the-great/stuffcloud/issues/53) (SPEC 8.3), D9 of [hosting.md](../security/hosting.md)
- Fills part 4 and the open point "whether Caddy or `edge` sends a text that is read once" of [ADR 0060](0060-the-edge-process-and-its-file.md), and changes details of its
  decisions 14 and 15 (below)

## Context

- An owner wants to hand somebody a text that is gone after it was seen: a code, an address, a password for something else.
- Programs that make previews open every link that somebody sends. Looking must not use the text up.
- Two people can confirm at the same moment, `app` can be stopped, and each step can be the last one before the power fails. **When in doubt the text is gone and not seen twice.**
- `edge` reads one small file, which `app` replaces as a whole. It has neither the database nor the files of the sites, and should not get them.
- Backups, the trash of the store and the blocks of a disk keep things longer than a page can say.

## Decision

1. **`once` belongs to the text** (`PUT .../text`), and only a text can have it: one page with everything in it (D9). It has to be named like every other field, so a client that does not know it cannot make a text for everybody of one that
   can be read once.
2. **Every version gets a random id of 128 bits, and all its files lie in a directory with that name.** Caddy opens no file of such a site by its path, neither the page nor a raw file, whether somebody has read it or not. The id is in the
   database and in the file of `edge`. Its owner sees it, as the name of a directory in the list of the files and in the copy of the account; a visitor never does, and it would lead nowhere.
3. **The first page of the site is one of `edge`, which asks.** `GET` and `HEAD` change nothing, however often. Only `POST /.stuffcloud/view` with the one body of that form reads the text, from the origin of the site itself. A program that sends forms on its own is not stopped by that.
4. **`edge` notes it, and the note is what decides.** It makes an empty file with the id as its name (the mark), which works only if there is none, and brings the file and its directory to the disk. Then it reads its own file once more: the text has to be the same one
   still. Only then it answers with `200` and names the id to Caddy in the header `X-Stuffcloud-Text`. Of any number of requests at once one gets that answer. When no mark can be made, because the disk is full or the directory is not there, the answer is `503`
   and the text stays unread. When the mark was made and something fails after it (it cannot be brought to the disk, or the file cannot be read again), the answer is `503` too, and the text is gone without anybody having seen it.
5. **Caddy sends the page.** It opens `<id>/index.html` when `edge` said `200` and the header has the one form that an id has, sends the whole of it whatever part was asked for, with the headers of a text and `no-store`. It takes the
   header off every request on both listeners, and off every answer. So the content never passes `edge`, and a taken-over `edge` could let texts be read and could not read the files.
   - **A text counts as read before its first byte is sent.** Whoever hangs up, or whose connection breaks, has read it. The page that asks says so.
6. **`app` follows.** Every pass looks for the marks of unread texts, before it reads the database for the file of `edge`. In one transaction it blanks title, names and entity tag of the text, notes when it was read, and writes the audit row
   `site.text_read`, without anybody in it. A `GET` of the text by its owner looks for the mark too, so that answer is never old; that of the site is up to 5 seconds late. The mark goes last, when neither the file on the disk nor the database takes the text for unread.
   - A mark that `app` cannot remove does no harm: the text stays read. It is said in the log.
   - Unlike decision 14 of ADR 0060, `app` leaves files alone that are no marks, and says how many there are. It reads no mark, only whether there is one with a name that it knows, so nothing in the directory can lead it anywhere or hide a mark.
   - There is no largest number of files: `edge` makes marks only for ids in its file, so there are never more than unread texts. Reports will get a directory of their own.
7. **The content goes 30 seconds later**, page and raw files together with the directory. So long the one who reads it can be waiting for Caddy to open the page. Then the store has its usual pause, and what is left in the file of the database goes as after the deletion
   of an account ([ADR 0045](0045-export-and-deletion-of-an-account.md)). The table below says how long that is.
8. **A password comes first.** Without it a visitor gets the form for the password and is not told whether the text is still there.
9. **`once` and an edit link exclude each other.** Whoever has the link would read the text without using it up. Setting `once` ends a link in the same transaction, and answer and dry run say so (`edit_link_ended`). Making a link for such a text is a `409` with the
   reason. The same holds for making files of it ([ADR 0071](0071-converting-texts-and-files.md)): that would show it to everybody.
10. **The owner can read the unread text through the API, and that does not count.** They wrote it. After it was read they see that and when (`read_at`), and nothing about who. The copy of the account says the same.
11. **A new version is unread**, also with the same words. Whoever still has the old page that asks gets nothing with it, because the ids differ. The page that is written again after an update of the server keeps its id.
12. **When nobody can know, nobody gets the unread texts, and nothing is deleted** (`read_state: unknown`). An older database that was put back does not know what was read since. `app` notices that by its file for `edge`: each has a random number, and the database notes the last one, the one that is being
    written, and that `app` deleted the file itself. A file with another number, a missing one that `app` did not delete and a damaged one mean that. The log says it as an error with the number of texts, again at each start, and `stuffcloud_read_once_texts_unknown` counts them.
    - It can also be harmless: another server without the file, a volume that was forgotten. The app cannot tell that apart and never opens a text by itself. The operator says which it is: `stuffcloud-app site settle-texts read` lets all unread texts count as read (`presumed_read`, and their content goes),
      `site settle-texts unread` opens those that were closed. The API has both: `POST /api/v1/admin/texts/presume-read` and `.../confirm-unread`. Until then their owners still have the content, and visitors see the page of a text that was opened. Texts that are stored after that are not affected.
    - **A version that is on its way in is settled too**, in the same transaction: its publish can end after the copy was put back.
    - A mark that is there all the same decides it: the text was read.
    - A first start, an update from a version without this, a file of an older format, new keys, another group of the directory and an end of the process at any step are none of that.
    - When the file is there and cannot be read, nobody can say what it is. Then `app` changes nothing until it can, and says so.
    - Database and file put back together look right, and so does a database from a moment when `app` had deleted its file itself, put back without a file. Nothing can notice that, so `site settle-texts read` belongs to every restore ([EDGE.md](../EDGE.md)).
13. **Without `STUFFCLOUD_EDGE_MARKS_DIR` nobody can set `once`** (`409 read-once-not-configured`, `texts_read_once: false` in `GET /api/v1/hosting`). `edge` creates the marks and `app` deletes them. It is on a durable volume like the database, never on a `tmpfs`.
    - **The directory belongs to the user and group of `edge`, mode `0770`,** unlike `/edge`, which `edge` can only read. `edge` writes there while `app` is stopped, so it needs the right itself and not through a group of `app`. `app` has the group of `edge` as an additional one
      anyway ([ADR 0072](0072-a-group-of-its-own-for-edge.md)), and taking a file away needs a right to the directory only. So neither side gets a user or group that it did not have, and nobody else gets in.
    - A volume gets this owner from the image of `app`. The image of `edge` has no such directory: when its volume is forgotten, it can make no mark and shows no text. With a directory in the image it would note them in its container, and forget them with it.
14. **Limits.** `edge` has the places of its other forms for this one, takes at most 64 KiB, and checks the head before the body. The first page costs one look into the file, as the question for a password does. A name that nobody has and a text that is not public get
    the same answer from the internet as before.

How long the content is there after it was read, while everything runs:

| What | Until |
|---|---|
| A way for a visitor to the content | the moment it was read |
| Page and raw files | about two minutes at most: 5 seconds until `app` looks, 30 seconds, the pause of the store (10 seconds) and its next pass (a minute) |
| Title and names of the files in the database | 5 seconds. What is left of them in its file and its write-ahead log: about 10 minutes, or up to 70 when it was rebuilt shortly before |
| Blocks of the disk | nothing the app can do |
| Backups and snapshots | the operator's rules |

While `app` is stopped the content stays on the disk, and nobody gets to it. The page that asks promises only that nobody can open it here again.

## Consequences

- Positive: reading works, exactly once, while `app` is stopped, and after a crash or restart of either.
- Positive: the store, the way of a text to it and its limits are those of every text.
- Negative: a crash of Caddy or a broken line between `edge` and the reader loses the text. That is accepted (hosting.md, 4.3).
- Negative: whoever takes over `edge` can use up unread texts, and by deleting marks before `app` has seen them let one be read again. They still need Caddy to see one, as every visitor.
- Negative: before this, `edge` could write nowhere. Taken over, it can now fill the disk that the marks are on, close the directory to `app`, so texts that were read keep their content, and give a mark a wrong time. A small file system of its own for the marks limits the first
  ([EDGE.md](../EDGE.md)). The second is in the log and in `stuffcloud_read_once_marks_unread`. A time is never later than the clock of `app`, and only its owner sees it.
- Negative: when the volume of the marks is lost while `app` is stopped, texts that were read since `app` stopped can be read again. Nothing else knows about them.
- Negative: an operator has one more directory with rights to set, and one more step after a restore.

## Open points

- The switch for the owner in the web app: [#58](https://github.com/Mozra-the-great/stuffcloud/issues/58).
- Metrics of `edge`: H-16.

## Alternatives considered

- **`edge` sends the content**, from its file or a volume: a taken-over `edge` would have all unread texts, internal ones too.
- **`edge` asks `app`**, or writes to a database that both have: it would not work while `app` is stopped, and `app` would open a file that the internet can reach through `edge`.
- **`edge` moves or deletes the page itself**: it would need the right to write to the files of the sites.
- **An ordinary link that reads the text, or a cookie**: programs that make previews follow links, and a cookie does not know the second reader.
- **Marks by time instead of random numbers in the file** to notice a restore: clocks go wrong.
- **An edit link that stays next to `once`**: whoever has it reads the text as often as they like, and the owner believes otherwise.

## Links

- SPEC sections 8.3 and 16, [hosting.md](../security/hosting.md) (HT-10, HT-11), [EDGE.md](../EDGE.md), [ADR 0060](0060-the-edge-process-and-its-file.md),
  [ADR 0063](0063-the-password-of-a-site.md), [ADR 0067](0067-texts-as-sites.md), [ADR 0069](0069-edit-links-of-texts.md)

## Addendum: a page of its own while nobody can know (2026-12-27)

Decision 12 gave visitors the page of a text that was opened, also when nobody knew that. The owner of the project decided otherwise: that page can be wrong, and whoever got the address then believes that somebody else has read the text.

- **The page says that the text is locked at the moment, and to ask the person who sent it.** It does not say that the text was opened, and does not promise that it comes back. After `settle-texts read` the page for an opened text follows, after `settle-texts unread` the one that asks.
- **The status is `423` (Locked).** `410` says for good, and caches and search engines may act on that; this is not for good. `503` says that the server has a fault and that it is worth trying again soon, but only a person can end this. `403` is the answer to a wrong password here,
  and `409` that to a form for another version of the text. `423` is not one of the statuses that a cache may keep by itself, and the page has `no-store` like all of them.
- **The file of `edge` has a third state for it, without the id of the text.** So `edge` cannot make a mark for such a text, whatever a visitor sends, and a taken-over `edge` does not learn the id. `GET`, `HEAD` and `POST` get the same page. A password still comes first, and an
  internal text still looks like an unknown name from the internet.
- **That is a new format of the file (4).** Decision 3 of [ADR 0060](0060-the-edge-process-and-its-file.md) holds: until `app` and `edge` are of the same format, `edge` answers `503` for every site that it decides about, opens nothing and makes no mark. The order does not matter for that.
  `app` recognises its file by the random number, which is in every format, so an update or the way back never makes a text one that nobody knows about, wherever the process ends. The keys for the cookies are not taken from a file of another format, so visitors give the password of a site again.
- When the disk is full after `settle-texts read`, the old file stays although it still says "locked": it shows nobody the text, and without the file the sites with a password would be closed.
