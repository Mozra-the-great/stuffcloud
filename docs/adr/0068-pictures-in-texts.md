# ADR 0068: Pictures in texts, and the settings of texts

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#51](https://github.com/Mozra-the-great/stuffcloud/issues/51), after two decisions of the owner of the project (2026-12-25)
- Solves two open points of [ADR 0064](0064-the-page-of-a-text.md) and [ADR 0067](0067-texts-as-sites.md), and adds kinds to the route files of
  [ADR 0049](0049-how-caddy-learns-which-sites-exist.md)

## Context

- A picture in Markdown was a link. Whoever writes a guide wants to show pictures. But a picture is loaded from the server that it is on, and **that server learns the network address of everybody who
  reads the page**, and when. The readers cannot see that before it has happened.
- The largest text was a rule of the program. An operator with a small server wants less.
- A text was served with the headers of the site of an account, which may run scripts and load from anywhere. Only the policy inside the page forbade that.
- When an admin forbids pictures, that has to count at once, not when the last of thousands of pages has been written again.

## Decision

1. **Two switches, and both have to be on.** The admin allows pictures for the instance (settings group `texts`, field `pictures`, on at first), and the owner of a text wants them for this text (field `pictures`
   of the text, off at first). With one of them off there is a link to each picture, as before.
   - The wish of the owner is kept while the admin forbids pictures. A `PUT` with it is accepted, so that one document can be sent to every instance, and `meta.pictures_shown` says what is the case.
2. **What a page with pictures may do**: load pictures over `https:`, and nothing else. `<img>` has the address, the words and `loading="lazy"`, and no other attribute. The browser sends no referrer, so the server
   of the picture does not learn the address of the page. It still sees the address of the reader and which picture was asked for.
   - **A page shows 500 pictures at most**, and has a link to each one after them. `loading="lazy"` is no limit: a picture has no height before it is there, so all of them are near the reader. Of a page of 960 KB with 33 487
     pictures Chromium asked for 21 200 at once.
   - An owner who gives every text a picture of its own can count its readers that way; the documents say what a picture tells.
3. **Texts have header sets of their own**, stricter than those of any other site: no scripts, nothing loaded, and with pictures `img-src https:` in addition ([hosting.md](../security/hosting.md), section 6.2). So the policy
   inside the page is no longer alone. Files with scripts would not run there either.
4. **The web server learns it from the name of the route file**, as everything else: the classes `text` and `text-pictures` stand next to `account` and `anonymous`. Which one a text gets is decided from the page
   (was it written with pictures?) *and* from the settings of the admin.
   - **The answer to the admin comes when the route files are changed.** From then on no page that a browser asks for loads a picture, whatever is in it. A page that a browser has kept
     is another matter, see the consequences. When a route cannot be changed, the answer is an error that says so (ADR 0050).
   - The pages follow at ten a minute. Until then a page without permission shows the words of a picture instead of a link. `meta.pictures_shown` is `false` from the answer on.
   - The other way round a page gets its pictures when it is written again.
   - With two route files for one site the stricter one counts: `text` before `text-pictures` before the others, and protection and visibility before all of it. A password, a take-down and an end work as for every site.
   - When the settings cannot be read, no text has pictures.
5. **A page is written again when it is not as it would be written now**: another renderer, or pictures that are there and should not be, or the other way round. It is the pass of ADR 0067 with one more reason.
6. **The entity tag of a text without pictures is what it was before there was a choice.** The raw files of every text are compared with it, so a new field must not change it. `pictures` is in the tag only when it is on.
7. **The sizes are settings, below fixed bounds** (changed with [#539](https://github.com/Mozra-the-great/stuffcloud/issues/539); at first an admin could only ask for less):

   | | Default | From | To |
   |---|---|---|---|
   | `max_files` | 50 | 1 | 200 |
   | `file_kilobytes` | 1000 | 1 | 10000 |
   | `text_kilobytes` | 2000 | 1 | 10000 |

   - **The bounds come from measurements** (release build, one core; the worst of about 50 shapes of Markdown and code):

     | Text | Rendering | Memory for the work | Page | Usual lines in a browser | 2 million lines with 4 characters |
     |---|---|---|---|---|---|
     | 2 MB | 63 ms | 41 MB | up to 12 MB | about 1 s | (400 000 lines) 2 s |
     | 5 MB | 165 ms | 81 MB | up to 27 MB | | |
     | 10 MB | 298 ms | 153 MB | up to 52 MB | 2 to 7 s | 11 s in Firefox, 26 s in Chromium |
     | 20 MB | 605 ms | 309 MB | up to 102 MB | | |

     The server could do more than 10 MB. The browser is what ends it: a page of a log or a table opens in a few seconds at 10 MB, and everything above would mean waiting for a page that nobody reads. Without line breaks Chromium takes longer:
     a single line of 2 MB took it 18 to more than 40 seconds, and it did not finish one of 10 MB in that time. It cuts a page off after 33 million pixels, which is about 1.5 million lines, and **5 million lines with one character each crashed the page in Chromium**. The raw file is there for all of them.
   - **The memory that the server keeps for texts follows the setting**, not the bound: measured, up to 0.2 GB with the defaults and 0.4 GB at 10000 ([ADR 0067](0067-texts-as-sites.md), decision 5). The admin page, the help of the command line and the README say so.
   - 200 files are what a page still lists. Each is a file on the disk, and counts for the limits of the account.
   - They count when a text is stored. **What is there stays**: it is read and its page is written again, whatever the settings say now. Its owner can change the title and the switch for pictures while the files stay as they are. When
     the files change, the text has to keep to the settings.

## Consequences

- Positive: an admin can stop every picture of every text with one request, and it holds with the answer.
- Positive: a mistake in the renderer is caught by the headers as well as by the policy in the page.
- Negative: Caddy asks for up to 14 names instead of 6 for a site on the LAN, and for an unknown name. They are lookups in one directory.
- Negative: **the configuration of Caddy and the app have to be updated together.** An older Caddy does not know the new kinds, so it answers "not found" for texts. No other site is affected.
- Negative: somebody who has a page open keeps the pictures that are loaded. **The back button shows a page from the memory of the browser, with the headers that it had then**, and asks the servers of its pictures again (tried
  in Chromium and Firefox). A normal visit and a reload ask Caddy and get the new headers. `Cache-Control: no-store` would close that, and every visit of every text would load the whole page instead of a `304`: too much for a page
  that its reader has seen with these pictures already.

## Alternatives considered

- **The app fetches the pictures and stores them**: the server would load any address that somebody writes into a text, which is a way into the network of the operator, and it would host the pictures of others.
- **A proxy for pictures**: the same, and with every reader.
- **Only the policy inside the page**: it cannot follow the admin at once, because every page has to be written again for that.
- **`img-src` with the hosts of the pictures in the text**: a header of its own for every site, which the route files cannot say, and it protects nobody: the owner chooses the hosts.
- **Refuse a text with pictures while the admin forbids them**: a document that was read from one instance could not be sent to another, and switching off would make stored texts invalid.
- **Larger texts, with the same number of renderings, bodies and answers at once**: at 10 MB each of them is five times as large, so the instance would need five times the 0.2 GB instead of twice as much.
- **Room for the largest possible text on every instance**: a small server would pay for a setting that nobody has changed.
- **A setting without a bound**: a page that no browser opens, and a request that takes all the memory.

## Links

- `crates/core/src/text_settings.rs`, `crates/core/src/site_route.rs`, `crates/core/src/headers.rs`, `crates/text/src/page.rs`
- SPEC sections 8.1 and 10; ADR 0032, ADR 0049, ADR 0050, ADR 0064, ADR 0067
