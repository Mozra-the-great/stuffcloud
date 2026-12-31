# ADR 0084: What moderators do about a site, and a blocklist for content

- Status: Accepted
- Date: 2026-12-31
- Decided in: issue [#55](https://github.com/Mozra-the-great/stuffcloud/issues/55), part 2. The owner decided that the person affected can write an appeal in the app, that admins set the largest numbers of the blocklist, that a take-down lists the pages,
  scripts, documents and programs of a site first, and that the owner of a site reads a sentence of the moderator; everything else is a proposal of the pull request
- Builds part 2 of [ADR 0082](0082-reports-about-sites.md), all but the preview, and changes its decisions 8, 9, 10, 15 and 16 (the addendum there says how). The preview is a pull request of its own

## Context

- A blocked site stays offline, but its owner puts the same files online under another name a minute later (HT-05, HT-13 in [hosting.md](../security/hosting.md)). There are many ways to publish: single files, a folder, an archive, a text, an edit link, a later version, a site without an account.
- What is published is untrusted and large, so a comparison must not cost more than its size, whatever somebody puts into it.
- Whoever is blocked has to learn that and be able to answer, and must not learn who reported them or what exactly was recognised.

## Decision

### What a moderator can do

1. **The answer to a case has everything in one step** (`POST /admin/reports/{id}/handle`): take the site down, put its content on the blocklist (on unless switched off), a message to the owner, and delete the site. So a reported site is down in two clicks and cannot come back under another name. To delete a site needs a note,
   and its name stays held for nobody. The note is for moderators, the message is for the owner; the page and the documents keep them apart.
2. **The block of a site is a document** (`PUT /admin/site-blocks/{site}`, by the id or the address of the site): note, message, note on an appeal, and whether the content is blocked. It also blocks a site that nobody reported. It has an entity tag of its own, so two moderators do not overwrite each other, and a note does not change what the owner sees.
3. **Ban** (`POST /admin/reports/{id}/ban-owner`) is the way to disable an account that admins have, with its rules: nobody bans themselves or the last admin. **A moderator bans ordinary users only**; accounts of moderators and admins are the business of an admin. It is a step of its own and not a field of the answer, because it needs a session that
   has just proved who it is, and taking a site down must not wait for that. A token cannot do it.
4. **A preview is not part of this.** It shows untrusted content to somebody with rights, so it gets its own origin, its own threat model and its own review: only on the listener of the local network, never on the origin of the app or through the tunnel, in a frame with an empty `sandbox`, also for a site that is taken down.

### The blocklist

5. **Three kinds of entries, which are their own key**: `sha256:` and the hash of a file, `path:` and a pattern for a whole path with `*` for anything, `text:` and a text that a file contains. Paths and texts are compared without the case of ASCII letters. An entry has a reason that only moderators see. Entries are resources
   (`/admin/blocklist/{entry}`, `admin:blocklist`) and can be managed as code.
6. **No regular expressions.** `*` is matched from left to right at the first place, which never has to be taken back, and all texts are searched for in one pass with `memmem`, whose cost is linear for every input. A pattern has at most 200 bytes and 8 `*`, a path needs 4 bytes besides `*` and a text 8, or one entry would block nearly everything.
7. **One place asks.** Every way to publish ends in the same function of the store keeper, `site_work::carry_out`. It asks after nobody can change the version any more and before the web server gets it. A site that was offline and comes back without a new version (put up again, a new end) is asked there too. Sites without an account go the same way.
   When the list or a file cannot be read, nothing is published.
8. **The refusal says nothing but itself** (`content-blocked`): not which file, not which entry, or somebody would try until it goes through. The audit log notes that it happened (`site.content_refused`), without the file.
9. **The files of a blocked site go on the list by themselves**: at most 200 of a site, HTML pages, scripts, documents, archives and programs first, and every file when it has none of them. A picture or a style sheet that many sites share is not what makes a site a trap. Empty files never. The app reads them a moment after the block, so the command line can do it too and a crash loses nothing.
   The entries say which site they come from, and go when its block ends.
10. **A new entry does not take anything offline.** It holds for what is published from then on. To search everything that is online on every change would cost the disk of all sites, for something that a moderator does one by one.
11. **How many** (settings group `blocklist`): 10 000 hashes, 100 paths and 50 texts, which an admin can change. A lower number takes nothing away and only refuses new entries. The upper bounds are 100 000, 1 000 and 200, because each publish reads all entries and compares every file with them. Measured in a release build on a desktop computer:

    | | default | bound |
    | --- | --- | --- |
    | to read all hashes, while the database is locked | 5 ms | 41 ms |
    | texts of 200 bytes in 20 MB (random bytes, and bytes that nearly match each) | 0.04 s | 0.13 s |
    | paths with 8 `*` against 10 000 paths of 830 bytes | 0.02 s | 0.18 s |

    So a site of 200 MB, the most an account has by default, takes 1.3 s of one processor at the bound, on top of 0.1 s for its hashes. Ten times as many of each would hold up the publishing of all sites, one after the other.

### Appeal

12. **The owner of a blocked site writes one appeal for each block** (`POST /sites/{domain}/{name}/appeal`, `stuffcloud-app site appeal`, the page "Your storage"): at most 1 000 characters, with the rules of every free text here. It cannot be changed: a moderator may have read it already, and one is enough to look again. A new block allows a new one.
    It counts in the pace of changes of sites. Moderators read it with the case and with the block, and can list the blocks that have one. **It is a text of a stranger for them**: shown as text, without links. The audit log has `site.block_appealed` without a word of it.
13. **Who has no account to log in with writes to the contact for misuse**: a banned person, and whoever made a site without an account. Moderators note what came that way and what became of it in the note on an appeal, which the owner does not see. The answer to an appeal is the release of the site, or another message.
14. **The appeal goes with the block**: when the site is released or deleted, or its account is. It is in the copy of the account.

### Names and what an owner can find out

15. **A name that is held only because reports wait** is held until somebody decides. When the moderator closes the reports without a measure, the name is held for its last owner if it would have been without them, and free otherwise ([ADR 0055](0055-only-names-that-were-in-use-are-held.md)). When the moderator takes the site down although it is deleted, the name stays held for nobody, and the hashes of its files, which were read before they went, go on the list.
    Such a hold ends 90 days after the deletion at the latest, also when nobody has decided.
16. **They count for the limit of sites of the account** while reports wait. Otherwise somebody could report and delete sites of their own to keep any number of names from others.
17. **Every deletion says the same**: that the name can stay held. It does not say that a report is the reason. Whoever deletes a site and asks for its name again can still find out that something waits; that cannot be hidden, because the name would have to be given away.

## Consequences

- Positive: "take down" holds for the content too, by every way to publish, also for people without an account.
- Positive: whoever is blocked learns it, reads a sentence and can answer without an address for mail.
- Negative: **one changed byte is another hash.** The list stops who uploads the same again, and not who wants to get around it. Texts and paths catch more, and moderators can ban.
- Negative: archives inside a site are compared as a whole and not opened, and a text in another encoding, compressed or put together by a script is not found.
- Negative: a hash is one entry, also when two blocked sites have the file. The release of the site that brought it takes it away.
- Negative: a text that harmless pages have too blocks them as well. The page says so, and the owner of such a site learns only that something is blocked.
- Negative: the hashes of a deleted site that waits for a decision, and the case, go with a deleted account. Whoever deletes the account faster than a moderator decides gets around the list, and not around the hold of the name.
- Negative: a hash says whether somebody has a certain file. Only moderators and admins see the list.

## Alternatives considered

- **Regular expressions**: a pattern that takes minutes on the right input, written by a moderator in a hurry and fed by a stranger.
- **Compare at the upload**: whoever uploaded before the entry was made would get through, and every way to upload needs a check of its own.
- **Hashes that find similar files** (ssdeep, TLSH): more dependencies and false hits that nobody can explain to an owner. Possible later as another kind.
- **An appeal that can be changed, or a conversation**: that is a mail box, with everything that belongs to it.
- **A message in the note's place**: then a moderator has to remember who reads what they write.
- **Ban as a field of the answer** (as ADR 0082 planned): then every take-down would need a new proof, or the ban none.

## Links

- SPEC 5, 6, 8.6, 10; [hosting.md](../security/hosting.md) HT-05, HT-12, HT-13, D5; [EDGE.md](../EDGE.md); issue #55
