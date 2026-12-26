# ADR 0071: A text becomes a site with files and back in one request, and what a site is changes with its publish

- Status: Accepted
- Date: 2026-12-26
- Decided in: issue [#534](https://github.com/Mozra-the-great/stuffcloud/issues/534), decided by the owner on 2026-12-25 (SPEC 8.1)
- Supersedes a part of decision 1 of [ADR 0067](0067-texts-as-sites.md): "after that a site stays what it is". The rest of it stays

## Context

- A site is a text or has files. The way from one to the other was to delete the site and to take its name again. That loses the password, the end and who may see it, and for a moment the site.
- A raw file of a text is served as `text/plain`, whatever its name says. On a site with files the name decides: `index.html` is a page, and `app.js` runs. Whoever has the edit link of a
  text ([ADR 0069](0069-edit-links-of-texts.md)) can put such a file there, and it does nothing until the site has files.
- A conversion throws something away that cannot be brought back.

## Decision

1. **From a text to files: `POST /api/v1/sites/{domain}/{name}/text/to-files`.** The raw files become the files of the site, under the names that they have in the text, so `raw/notes.md.txt` is `notes.md` then.
   They are published at once. The page of the text is not among them: it is made by the server from these files, somebody who goes on by hand has no use for it, and it would be old at the first change.
   - So the address of the site alone shows nothing (`404`) unless a file of the text is called `index.html`. The answer says so (`start_page`).
   - What goes is the page, the title, the chosen languages, whether there are pictures, and the edit link. `diff` has it.
   - A text with a file that no site can have (`shell.php`, `docs/security/hosting.md` section 7) is refused. Its owner gives the file another name first.
2. **A file that gets another type needs a yes, and the yes is about one text.** The answer says for each file with which type it is served then, whether browsers save it, and whether that is something else than now
   (`changes_type`). When it is so for any file:
   - a dry run shows it, and needs no yes;
   - without `"accept_types": true` the request is refused with `422`, and the detail names the files;
   - with it, `If-Match` has to have the entity tag of the text, or it is `428`. The tag covers the content. So somebody with the edit link cannot put another script there between the look and the yes.
     It is a hash of 128 bits, so somebody with the link who wants the yes for one text to hold for another needs two texts with the same tag, about 2^64 hashes. That is accepted.
   - A web page sends the tag of the text that it has shown to its owner, and not the one that a later dry run returns: that could be about a text that nobody has looked at.
3. **From files to a text: `PUT .../text?replace_files=true`.** It is the request that every text comes with, so its rules, its limits and its places in memory hold without a second set of them. Without the parameter a site with
   files refuses a text as before. The parameter is the yes, and `replaced_files` in the answer and in a dry run says how much goes. While the site has files there is no text whose tag a client could know, so
   `If-Match` is the tag of the site then. `If-None-Match: *` stays "only if the site has no text yet", which holds. An edit link cannot use the parameter.
4. **What a site is changes in the transaction that finishes the publish**, as in ADR 0067. The same transaction deletes the record of the text and its edit link and writes the audit rows (`site.text_to_files`, `site.files_to_text`,
   `site.edit_link_removed`). So a link opens the text until its files are published and nothing from then on. It does not come back with the next text: its hash is gone.
5. **The name, who may see the site, the password and the end stay.** A site that is offline stays offline. One that is over is refused as a text that becomes files, and needs an end first. A text for a site that is over brings it back with
   the default end, as every text does.
6. **Until the publish nothing has changed.** The files on their way are a version that only this request fills and publishes. It has the mark of an archive that is being unpacked ([ADR 0065](0065-a-site-from-an-archive.md)), so a start of
   the app drops one that was cut off, and nothing new is stored for it. The pass of the store keeper drops one that is left behind by a database that failed. When the store refuses the publish, the version goes too. A publish that has
   begun is finished by the server.
   - **No other request gets at such a version**, also not in the moment after a refused publish: a version without a text on a site that is a text belongs to a conversion (`Site::has_whole_version`), and uploads and `publish` refuse it. Otherwise it would be
     a way around the yes.
   - The two contents count for the account together until the old one is gone, as with every publish.

| At the same time | What happens |
|---|---|
| Another text, a change through the link, a page that the app writes again | One comes after the other: the second waits for up to five seconds. A change through the link that comes second finds no text (`401`). A conversion that comes second is about another text (`412` with `If-Match`) |
| A version with files, an archive that is being unpacked, a publish | `409` for whoever comes second; nobody's version is thrown away |
| Taking the site offline | It goes offline at once and stays so with the new content |
| The end of the site, the zone switched off, before the publish begins | The conversion is refused, and the site stays what it was. After that the publish is finished, and nobody gets to see it |
| The site or the account is deleted | The conversion ends with `404`, and its files are deleted |
| A new edit link | It ends with the text, like the one before |

## Consequences

- Positive: a conversion keeps what somebody has set, and no visitor sees half of it.
- Positive: password, limits, end, export and deletion need no code for it. The database has no new column.
- Negative: there is no way back to the old content. Whoever wants to keep it reads the text or the files first.
- Negative: between the change on the disk and the transaction the new content is served by the headers of the old kind. That is a moment, or until the server is back after a crash. From a text to files these forbid every script,
  so a page of the text cannot run one in it. They are the strictest ones there are only for a text without pictures: with pictures they let a page load pictures from every `https:` address until then. From files to a text they are those of a site with files, and the page of a text has no script.
- Negative: a client that converts a text with a page or a script needs two requests. That is meant.

## Open points

- The web pages come with [#58](https://github.com/Mozra-the-great/stuffcloud/issues/58), with a question that names what is lost.

## Alternatives considered

- **The rendered page as `index.html` of the new site**: the address would show something at once. But it would be a page that nobody wrote and that does not follow its files, and it could take the place of an `index.html` in the text.
- **A version that its owner looks at and publishes**: the yes would be about files that somebody can still change, and the text could be another one by the time of the publish.
- **Refuse texts with pages and scripts**: turning a pasted page into a site is a reason to convert.
- **Serve converted files as plain text for ever**: a site would have files with a history, and the web server would need to know it.
- **The yes as a list of names**: it says nothing about what is in the files.
- **`DELETE .../text`, or a field `kind` in the site**: neither says what the site shows afterwards.

## Links

- SPEC sections 8.1 and 10; ADR 0049, ADR 0056, ADR 0065, ADR 0067, ADR 0069; `docs/security/hosting.md` section 7.
