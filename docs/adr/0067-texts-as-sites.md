# ADR 0067: A text is a site whose version is stored and published in one request, and its raw files are the text

- Status: Partly superseded by [ADR 0071](0071-converting-texts-and-files.md) (decision 1: a site can change what it is when its owner asks for it)
- Date: 2026-12-25
- Decided in: issue [#51](https://github.com/Mozra-the-great/stuffcloud/issues/51), part 2 (SPEC 8.1)
- Uses the page of [ADR 0064](0064-the-page-of-a-text.md), the versions of [ADR 0056](0056-the-life-of-a-site.md) and the store of
  [ADR 0057](0057-hosting-in-the-running-app.md)

## Context

- ADR 0064 makes the page of a text and its raw files. Somebody has to be able to save one, read it for editing, and replace it.
- A site has an owner, an end, a password, a place in the limits of its owner and a way to be taken down. A text needs all of that.
- A saved page is as old as the renderer that wrote it. A mistake in the renderer that was repaired must not live on in old pages.
- Rendering costs up to 150 ms of a core and 70 MB for a text of 2 MB, and its page is up to eight times as large as the text.
- "Burn after reading" (#53, since then [ADR 0074](0074-a-text-that-can-be-read-once.md)) is for texts only, so a text has to be recognisable.

## Decision

1. **A text is a site like any other**, made with the same requests, below the same rules. What its *published version* says is what it is: the table `site_texts` has a row
   for the sites that show a text, and only for them. The row changes in the transaction that finishes the publish. There is no second field that could say something else.
   - While nothing was published, the next version decides. After that a site stays what it is: a text refuses versions with files and archives (ADR 0065), and a site with files refuses a text. While an archive is being unpacked no text is stored, and the other way round: a site has one new version at a time. A way from one to the
     other would lose files that somebody sent, or a text that somebody can still edit, without a question.
2. **`PUT /api/v1/sites/{domain}/{name}/text` is the whole version.** It has the title and all files, and it checks, renders, stores and publishes them through the
   draft, the reservation and the atomic publish that every version has. A client sends one request, and there is never half a text. `GET` returns the same document with `meta`.
   - **The entity tag is that of the text**, not of the site: it is made from the site and the document. Whoever extends the site meanwhile does not stop an edit, and two people who edit do not
     overwrite each other. The same text again changes nothing, and nothing is written.
   - The end of the site is no part of the text. `?lifetime=` sets it with the publish, as the body of `publish` does for files. Without it the site keeps its end; one that was never
     published, or is over, gets the default of the instance.
   - A site that somebody took offline stays offline. Correcting a text is not a decision to show it.
3. **The raw files are the text; the database does not have it a second time.** It keeps the title, the names, the chosen languages, their order and the entity tag. `GET` reads the
   files and compares them with the tag: a text that was replaced in this moment is read again, and files that somebody changed outside the app are said to be wrong (`503`) instead of being shown as the
   text. So deletion, the storage limits and the copy of an account hold for texts without a rule of their own.
4. **The number of the renderer is kept with each page** (`RENDERER` in `crates/text`). A test fails when the page of its sample changes and the number does not.
   - The pass of the store keeper writes the pages with another number again, ten in a minute, from the raw files and through the normal publish. "Another", not "an older": after a step back to
     an older version of the app its pages are its own again.
   - That is no write of the owner. It changes neither the end nor the state, needs no free storage of the account and no right in the zone, and leaves no row in the audit log.
   - **When it fails, the old page stays**, the log has a line with the number of the site, and `meta.text.rewrite_failed_at` of the site says since when. It is tried again a day later, so one broken site does not
     use up every pass. **The try is noted before the work**: a text that ends the whole process does not do it again at every start.
   - Each site is read again when its turn has come, and a failure is noted only for the text it was about, so one that is replaced or deleted meanwhile has not failed, and does not count as one of the ten.
     "The same text" is one with the same entity tag, not the same bytes in the database: another version of the app may write the row in another way.
   - A disk without room, and others who render at this moment, are no failure of a text. The store keeper never waits for a rendering: it leaves that text for the next pass and goes on with the others, because a smaller one may find
     room. Only a disk without room stops the pass.
   - Sites that are over are left out. They are written again when their owner extends them.
5. **What texts take in memory is bounded, for one account and for all**, and what one client holds is never what others need for the store:

   | What | Shares, in all | For one account | Memory of one share, at most |
   |---|---|---|---|
   | Bodies, on their way in or waiting | 8 | 2 | 6.25 MB, 9 MB with the reserve of the buffer |
   | Renderings, from reading the body until the page is stored | 2 | 2 | about 65 MB: the text twice, 41 MB for the work, the page |
   | Answers of `GET`, until the client has all of it (`AnswerLimits`) | 4 | 1 | 8.4 MB (6.25 MB of JSON and the reserve of the buffer), and the text once more while it is made |

   - **A share is what a text of 2 MB needs**, the largest one with the defaults. An admin can allow up to 10 MB ([ADR 0068](0068-pictures-in-texts.md), decision 7), and a larger text takes as many shares as it has times 2 MB (`text_shares.rs`).
     **The size that counts is that of its files, or a third of their JSON when that is more** (`size_of`, noted with the text). JSON writes a character in up to three times its bytes, but a control character in six: 2 MB of them are 12 MB in
     an answer, which is two shares. It also gives the limit of the body, so whatever a `GET` answered can be sent back.
     How many there are follows the setting `text_kilobytes`, so **an instance that changes nothing needs nothing for larger texts**:

     | `text_kilobytes` | Shares of the largest text | Bodies, in all and for one account | Renderings | Answers | Measured: process at its peak | Above idle |
     |---|---|---|---|---|---|---|
     | up to 2000 | 1 | 8, 2 | 2 | 4 | 271 MB | 201 MB |
     | 4000 | 2 | 8, 2 | 2 | 5 | 245 MB | 175 MB |
     | 6000 | 3 | 11, 3 | 3 | 6 | 321 MB | 251 MB |
     | 10000 | 5 | 17, 5 | 5 | 8 | 458 MB | 388 MB |

     (Release build with two heaps, as below. 20 accounts read slowly, four store one text after the other, others hold their bodies, all with the worst texts, control characters among them, one shape after the other. Runs of 30 to 60 seconds: the row 2000 is the higher of two and the row 10000 the highest of three, and
     the same run differed by up to 50 MB. The rows 4000 and 6000 come from **one run each**, so they can be that much too low, and 4000 is not less than 2000.)
     **These are no upper bounds**: how many holes the heaps get depends on what came before. So plan with more: 0.3 GB for the process with the defaults, and 40 MB for each 1000 KB above 2000, so 0.6 GB for the largest setting.
   - It always takes four accounts to hold all shares for bodies, as with the defaults. **An account that has given away an edit link counts twice, here and in the numbers below**: its links have as many places and as much time of their own, so two such accounts are enough ([ADR 0069](0069-edit-links-of-texts.md), decision 9). For answers fewer are enough when texts can be larger than 4 MB, see below. Renderings have only what the largest text takes: nothing that a client does makes one longer. They come in the order in which they ask, so small ones do not
     keep a large one waiting.
   - **A change of the setting counts for the next request.** Whoever has shares keeps them until it is done, and those who ask then see how many there are now: after a step down they wait or get a `429` until enough of the old ones are gone, and
     after a step up there is more room at once. A body is taken up to the limit that held when it began, and its text is checked by the settings that hold when it is there. A stored text that is larger than what is allowed now counts as if the
     setting had its size while somebody reads or replaces it.

   An answer is never longer than the body that brought the text: a character that JSON has to escape was sent escaped. Usual texts are read with a few MB.
   - **The image of the app sets `MALLOC_ARENA_MAX=2`.** The allocator of glibc makes up to eight heaps for each core, and large buffers leave holes in all of them. Measured on 16 cores with a release build, with all places taken by the
     worst texts for 15 to 20 seconds (process at its peak, and three seconds later; idle it has 70 MB):

     | | Peak | Later | A login | `PUT` of 2 MB |
     |---|---|---|---|---|
     | as glibc does it | 774 MB | 720 MB | 15.1 ms | 184 ms |
     | `MALLOC_ARENA_MAX=2` | 196 to 271 MB | 86 to 147 MB | 15.5 ms | the same |
     | `MALLOC_MMAP_THRESHOLD_=131072` | 135 MB | 71 MB | 21.4 ms | 179 ms |

     A fixed threshold saves a little more, but the memory for the hash of every login is then new to the process, which takes 6 ms. Whoever runs the app without the image should set the variable too.
   - **An account has a place for an answer only for a part of the time.** Otherwise a few accounts that read slowly keep everybody else from reading. The seconds in which it holds a place are counted, those of a large text once for each share: 30 are free (so many times as many as the
     largest text has shares), and five seconds give one back. After that its next `GET` is `429`. **No pause is longer than five minutes**: an honest client on a slow line looks like one that keeps the place on purpose, and without that bound the owner of a
     large text who read 20 MB at 1 Mbit/s had to wait for 37 minutes. An answer takes 250 ms at least, so many quick ones count too. One that takes nothing for 10 seconds is cut off, and so is one that is slower than 128 KiB/s after
     30 seconds: this is stricter than for the copy of an account, which is much larger. Who finds no place waits for up to five seconds. **Four
     requests of an account wait at once**, and the next one is `429` immediately: 3000 of them took 64 MB.
   - **About twenty accounts together can still keep the four places** for as long as they like, each for its fifth of the time. **With the largest setting five are enough**: an answer with 8 MB takes four of the eight shares, may last for three and a half minutes, and the pause after it is not longer than five. That is the price of the short pause. Only reading a text for editing waits for them then, not a visitor of a site: Caddy sends the pages. It takes that many
     accounts that work together, and an admin can disable them.
   - **Sending texts has the same bound.** Whoever sends a byte a second holds places for bodies until the time limit, and four accounts could keep everybody else from storing a text that way. So the time until the body is there counts too, once for each
     share, whatever becomes of it (`held_time.rs`). Two minutes are free, so many times as many as the largest text has shares: four of the slowest bodies with the defaults, or 10 MB at 1 Mbit/s and more. Five seconds give one back, and no pause
     is longer than five minutes. To hold all places the whole time takes about forty accounts with the defaults and about fifteen with the largest setting. What the server needs afterwards does not count.
   - A body has at most three times the bytes of the largest text and 256 KiB, 6.25 MB with the defaults: a client that escapes every character that is not ASCII sends three times the text. The time limit for a request
     (`STUFFCLOUD_REQUEST_TIMEOUT_SECS`) counts once for each share of the body, so a larger one does not need a faster line. The body is read **straight into the document** (`core::lean`). A tree of all its JSON, as the other
     routes make one of their small bodies, took up to ninety times its length (measured: 571 MB for `"meta":[{"":0},...`). A test of its own measures the peak.
   - A client that sends or takes too slowly is cut off, by the limits for uploads and by those for answers above. The request takes one of the 16 places for calls of the store only when its body is there, and an
     answer gives its place back when the files are read.
   - Rendering runs on the threads for blocking work. **A thread cannot be stopped**, so a rendering that hangs would keep its place until the app starts again. The parsers are made so that this cannot
     happen (ADR 0064); should it happen, the log says so after ten seconds for each share.
6. **Two texts for the same site come one after the other.** The second one waits for up to five seconds, which is longer than a rewrite takes, so an owner does not notice that. Then it is `409`.
7. **What is left when something breaks**: the version of a text is of no use to anybody without the request that sent it, so it is dropped when the request fails before the publish, when the store
   refuses the publish, and at the start of the app. When the database fails in that moment, the next pass of the store keeper drops it: whoever makes a version has the site for itself, so one of a site that is
   free belongs to nobody. A publish that has begun is finished by the server, as with every version.
8. **Admins see that a site is a text, and how many files it has, not its title or its entity tag.** The title is content, and with the tag somebody could check a guess. This holds for the routes
   below `/api/v1/admin/sites` and for the command line.
9. **The command line of the server does not send texts**, as it sends no files: it does not open the store of a running app (ADR 0057). `stuffcloud-app site get` and `list` show what is a text. A program
   sends one with an API token and `sites:write`.

## Consequences

- Positive: password, take-down, limits, end, export and deletion apply to texts without code for them.
- Positive: `edge` can later ask one table whether a site can be burned after reading, and its page is one answer.
- Negative: to change one word a client sends the whole text again. It is 2 MB at most, or what the admin allows.
- Negative: after an update that changes the renderer an instance with many texts needs a while: 1000 pages take less than two hours.
- Negative: a site cannot turn from a text into files. Whoever wants that deletes it and takes its name again.

## Open points

- The size limits as settings of the admin, and pictures: decided in [ADR 0068](0068-pictures-in-texts.md).
- Who else may change a text: decided in [ADR 0069](0069-edit-links-of-texts.md), a link for editing.
- **Texts without an account** come with [#54](https://github.com/Mozra-the-great/stuffcloud/issues/54), and the web pages with [#58](https://github.com/Mozra-the-great/stuffcloud/issues/58).

## Alternatives considered

- **The text in the database**, and only the page in the store: every text would exist twice, count twice in the backup and need rules of its own for the storage, the copy and the deletion.
- **Upload the files as a version and publish it "as a text"**: several requests for one small thing, versions that are half a text, and a page that cannot be shown before the publish.
- **A field `kind` that is set when a site is made**: it has to be chosen before there is anything, and it could contradict what is published.
- **Render on every request**: Caddy sends sites without asking the app (ADR 0049), and a parser of hostile input would run for every visitor.
- **Write all old pages at the start of the app**: a start would take as long as there are texts, and one that fails could stop it.
- **A queue for renderings**: a client would have to ask when its text is ready, for work that takes less than a second.

## Links

- SPEC sections 8.1, 8.3, 8.4 and 10; ADR 0045 (copy and deletion of an account), ADR 0049, ADR 0056, ADR 0057, ADR 0064.
