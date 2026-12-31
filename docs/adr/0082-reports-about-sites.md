# ADR 0082: Reports about sites, and the block of a site

- Status: Accepted
- Date: 2026-12-30
- Decided in: issue [#55](https://github.com/Mozra-the-great/stuffcloud/issues/55). The owner decided how long reports are kept; everything else is a proposal of the pull request
- Closes the open point of [ADR 0056](0056-the-life-of-a-site.md) about a site that a moderator took down, and builds part 3 of [ADR 0060](0060-the-edge-process-and-its-file.md). It changes one detail of its
  decision 14: `app` leaves files alone that do not have the name of a report

## Context

- A visitor of a public site has to be able to say that it is a trap, without an account and without a script. The only process that a visitor from the internet reaches is `edge`, and that one must not write to the database of `app`.
- A report is a text of a stranger. It can be a lie, it can be sent by a script of the site itself, which has the same origin as the report page, and there can be any number of them.
- `POST /api/v1/admin/sites/{id}/take-down` puts a site into the state `unpublished`, and its owner puts it online again with one click. For a report that is no answer.
- The issue is too large for one pull request. This decision covers both parts, so that the second one fits.

## Decision

### Part 1

1. **The form is a page of `edge` at `/.stuffcloud/report`**, on every site, in German and English, without a script. It asks for a reason from a fixed list and has room for a note of up to 1 000 characters. It asks for no name and no address of the sender, and says so.
   The warning page, the question for a password and the pages of a text that can be read once link to it.
2. **The answer is the same for every address that reaches `edge`.** The file of `edge` has only the sites with a password, so `edge` cannot say whether there is a site, and it does not say it. Caddy answers for a site that a listener does not serve, as before, so an
   internal site stays unknown to the internet. `app` throws away what is about no site.
3. **A report goes to `app` as a file** in `STUFFCLOUD_EDGE_REPORTS_DIR`: strict JSON with the address, the reason, the note and the time, under a random name, written under another name, brought to the disk and renamed. The visitor reads "thank you" only after that. When it
   cannot be kept, the page says that too.
4. **The directory has an end, and nothing that waits is pushed out.** At most 20 reports about one site wait, and 1 000 files altogether. The first report about a site has a place up to 2 000 files. So a flood about some sites does not
   keep the first report about another out. A file has 4 KiB at most, so the directory stays below 8 MiB.
5. **Paces, in memory and without addresses:** a line (IPv4 address, /56 of IPv6) reports a site twice and then once an hour, and ten sites and then one in ten minutes. A network (/24, /48) has 60 and then one a minute. A site has ten and then two a minute. The hashes go two hours after two reports at the latest.
   A form that the browser sends without showing it (`Sec-Fetch-Mode` other than `navigate`, `Sec-Fetch-Dest` other than `document`) is refused before it counts, so a script of the site cannot use up the paces of its visitors in silence. Whoever uses up the pace of a site
   has put ten reports about it into the queue, so it is noticed all the same.
6. **`app` looks every five seconds** and reads the directory as hostile, as ADR 0060 says: names in one form only, no link, no pipe, at most one byte more than a report can have, 200 files in one pass. A report is in the database before its file goes, and the database knows its random name, so none is lost and none is there twice. The only
   exception: one that was only counted (decision 7) can be counted twice after a crash. A file with the name of a report that is none is deleted. **One with another name stays**: the variable can name the wrong directory, and a file system of its own has a `lost+found`. When
   there are so many that a report could be behind them, `app` says so.
7. **Everything about one site is one case** until a moderator has dealt with it. A case keeps 20 reports, and all open cases together 5 000. The others are counted for each reason.
   **The first one of each reason is kept beyond that**, so the owner of a site cannot hide what others say behind 20 harmless reports of their own. Those end at 20 000: then a report waits in its file, the directory fills up, and visitors read that theirs was not saved.
   Handled cases take no place of open ones. They have 5 000 reports of their own, and the case that was handled longest ago goes first. So the tables never have more than 25 000 reports, about 80 MB. A site takes one line of the queue, however often it is reported.
8. **A moderator closes a case** with a note, or **takes the site down**, which closes it too. The entity tag of a case changes with each new report that is kept, so with each new reason too. The page sends it when it only closes a case, so nobody closes a report unread. It does not send it to take a site down, or whoever goes on reporting could
   hold that up.
9. **A site that was taken down is blocked.** The block is a row of its own next to the state: the state goes on, and neither putting it up, nor publishing, nor a new end, nor an edit link brings the site online. Only a moderator ends the block.
   **Deleting the site does not get around it.** The block goes with the site, but the name is held for 90 days for nobody, its last owner neither, however long the site was online, whether the name was chosen or drawn, and whoever or whatever deletes it: the owner, an admin, the end of the site, or the end of the account. A hold that was longer stays longer.
   The same holds for a site that is deleted while reports about it wait, or whoever is faster than the moderator gets around the decision. An admin can release such a name like every other ([ADR 0047](0047-zones-and-names-of-sites.md)). These names do not count for the limit of an account. The block was planned for part 2 and is in part 1, because "take down" means nothing without it.
   The take-down in the list of all sites for admins stays what it was: a switch that the owner has as well.
10. **Who sees what.** Moderators have `moderation:read` and `moderation:write`, and see the site and the login name of its owner, no address for mail and nothing else about the account. The owner sees that the site is blocked and since when, and neither why nor that somebody reported it. Nobody sees who reported.
11. **The note is text, everywhere.** `core` turns control characters and the characters that change the direction of a text into U+FFFD before the note reaches a file, and `app` refuses a file where that did not happen. The page puts it on the screen as text and makes no link of it. No log line and no audit row has a word of it.
12. **How long.** A handled case is deleted 183 days after that at the latest, with its reports, and earlier when there are too many (decision 7). An open one waits as long as it takes. Both go with the account of the owner. The copy of an account has the block, and not the reports: they are the words of others.
13. **The audit log** has `report.handled`, `site.blocked` and `site.released` with the moderator. That a report came in is no row: there is nobody to name.

### Part 2

14. **A preview** of a reported site shows it as the internet sees it, in a frame with `sandbox` without `allow-same-origin` and without scripts, from the address of the site and never from that of the app. A site with a password or a text that can be read once has none.
15. **Delete and ban** are two more fields of the answer to a case, next to `take_down`. To ban is to disable the account, with the rules that this has for the last admin.
16. **A blocklist** has hashes of contents and patterns of names, as resources with a key (`admin:blocklist`). It is asked when a version is published, not when it is uploaded, so a version that was uploaded before is caught too. The hashes of a site that is taken down can be added in the same step.
17. **A block by hand**, without a report: `PUT /admin/site-blocks/{site}`. The path is there already, with `GET` and `DELETE`.
18. **What an owner can do about it**: a sentence for the owner that the moderator writes, apart from the note, and a contact from the settings. The time in which reports are dealt with and the contact for reports go into the documentation for operators.

## Consequences

- Positive: `edge` still knows nothing that it did not know, and has no database to write to. Reports arrive while `app` is stopped.
- Positive: every consequence of a block is in one condition of the query that says what is served.
- Negative: whoever takes over `edge` can write reports about any site, and fill the disk that the directory is on. A small file system of its own prevents the second ([EDGE.md](../EDGE.md)).
- Negative: **whoever has many networks can fill the directory while `app` is stopped**, or use up the places of open reports with cases that nobody handles. Then the first report of each reason about a site is still kept up to the numbers of decisions 4 and 7, and visitors are told when it is not. Two metrics show it: `stuffcloud_site_report_cases_open` and `stuffcloud_site_reports_stuck`.
- Negative: **an honest owner who deletes a site that somebody reported loses the name for 90 days**, unless an admin releases it. The server does not say so before: the answer to a deletion, also to a trial, tells of a hold because of a block, which the owner knows, and not of one because of a report, or it would tell that there is one (decision 10). Who asks for the name again reads that it is taken.
- Negative: whoever makes sites, reports them and deletes them can keep names from others for 90 days each without counting for a limit. The paces of decision 5 and those for making sites slow it down, the cases show it, and an admin can release the names.
- Negative: a site that is deleted before its first report has reached `app`, normally within seconds, is held only as [ADR 0055](0055-only-names-that-were-in-use-are-held.md) says.
- Negative: **the owner of a blocked site can make another site with the same content, under another name.** Only part 2 changes that. Until then a moderator asks an admin to disable the account.
- Negative: nobody is told about a new report. A moderator has to look, or somebody has to watch the metric.

## Open points

- The numbers in decisions 4, 5 and 7 are proposals. They are constants, no settings.
- Whether moderators get a mail about new reports: not asked for so far.

## Alternatives considered

- **`edge` calls `app`**: a report is lost while `app` is down, and `edge` needs a way to it, which ADR 0060 rules out.
- **`edge` asks whether the site exists**: it would need a list of all sites, also the internal ones, for an answer that nobody should get.
- **A state "blocked"**: the state would have to be remembered to come back after the block, and every step of an owner would need a rule for it. A condition next to it needs none.
- **The oldest report makes room for a new one**: then a flood deletes what is true.
- **One limit for everybody**: one stranger could keep all others from reporting.
- **An address or a mail of the sender**: a script of the site can read the form. It would be data about people that nobody needs to look at a site.

## Links

- SPEC 4, 8.6, 16.6; [hosting.md](../security/hosting.md) HT-05, HT-12, HT-13, D3, D4; issue #55

## Addendum (2026-12-31): part 2

[ADR 0084](0084-moderation-and-blocklist.md) builds part 2 without the preview, and says more exactly or changes what stands above:

- **Decision 7:** the reports of a pass of `app` that find no place go to its end, so a full table does not hold up the reports about other sites behind them.
- **Decision 8:** "nobody closes a report unread" holds for the reports that are kept. One that is only counted (decision 7) does not change the entity tag. Its reason is on the page, with the number.
- **Decision 9 and the consequences:** a name that is held only because reports wait is given back when a moderator closes them without a measure, and counts for the limit of sites of the account until then.
- **Decision 10:** the owner reads a message when the moderator writes one, and can answer with an appeal. An owner who deletes the site and asks for the name again finds out that something was the matter with it. Every deletion says the same about the name.
- **Decision 15:** to delete the site is a field of the answer. To ban its owner is a request of its own, because it needs a new proof of who asks.
- **Decision 16:** the blocklist has texts too, and the hashes of a site that is taken down are added unless the moderator switches that off.
