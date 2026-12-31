# What is stored about an account

For operators, for the privacy page and for whoever adds a table. The rules behind it are
[ADR 0045](adr/0045-export-and-deletion-of-an-account.md). The list of tables is
[`crates/db/src/account_data.rs`](../crates/db/src/account_data.rs) (`TABLES`): tests compare it with the schema, with this
page, with the export and with what is left after a deletion.

## Ways to it

| | Who | How |
|---|---|---|
| Copy of the data | the owner | `POST /api/v1/account/export?files=true`, after confirming the session: a ZIP archive with the files of the sites. Without `files=true`: the document alone |
| | the operator, for somebody who asks by mail | `stuffcloud-app user export <login>`: the document alone. The files of the sites are in `STUFFCLOUD_SITES_DIR`: what is online below `<domain>/<name>`, a new version below `.work/drafts/<id>`, with the names and ids of the document |
| Deletion | the owner | `DELETE /api/v1/account`, after confirming the session; `?dry_run=true` says what goes and gives the `etag` that the deletion needs as `If-Match`, so that it hits this account only |
| | an admin | `DELETE /api/v1/admin/users/{login}`, the same way |
| | the operator | `stuffcloud-app user delete <login> [--dry-run]` |

The copy is a JSON document (`account.json` in the archive), and with it the files of the sites, in `sites/<address>/published` and
`sites/<address>/draft` ([ADR 0058](adr/0058-the-copy-of-an-account-has-the-files-of-its-sites.md)). When files are missing, `site_files` in the document says so,
and `left_out` at each site why. A site whose row the server cannot read is not in it at all: `unreadable_sites` has its number. A copy is whole when its transfer ended well and `account.json` is in it. One that broke off can look like an archive all the
same: a program that searches for one can find a ZIP file among the files of a site. A copy ends with the session that asked for it, and it is no use of the session, so the idle timeout goes on. The document has everything about the account except what proves who somebody is (hashes of passwords, tokens
and codes, the secret of the authenticator app), numbers only the app can use (such as the key of a passkey) and what is
about somebody else (the address in an invitation).

The last admin who can log in cannot be deleted. Service accounts are nobody's and stay, also those a deleted admin made; the
answer names those to look at.

## While hosting is switched off

Without `STUFFCLOUD_SITES_DIR` nobody deletes files. So an account that has any stays, whoever wants to delete it, also in a dry run: the
answer is `site-files-remain`, and nothing changes. It has files while one of its sites was ever published or has a new version, or while files
of its deleted sites or dropped versions still wait. Every other account is deleted as always. A service account stays the same way.
The command on the host goes by the variables it is started with, so run it in the container of the app.

To delete such an account:

1. Set `STUFFCLOUD_SITES_DIR` to the directory of the sites again and restart the app.
2. Delete the account.
3. Wait until `stuffcloud_site_removals_waiting` in `/metrics` is 0, and two minutes more: the last files leave the trash of the storage.
4. Take the variable away again and restart the app.

**When the files are lost**, or you have deleted the directory, use an empty directory instead. Make the empty file `.work/hand-over` in it, as the user of the app, before
step 1. That tells the app that this is now the directory of this database ([SPEC 11](SPEC.md#11-operations)). It uses it when no other account has a published
site any more: until then the log says so, step 3 does not end, and the account can be deleted all the same.

## The tables

"Until" is the time it is stored without a deletion. A deletion takes it at once.

| Table | What it has of an account | Until | After a deletion |
|---|---|---|---|
| `users` | login name, e-mail address, role, when it was made, changed, disabled; since when it logs in through the sign-in provider only, and when that provider last said who the person is ([ADR 0081](adr/0081-accounts-that-log-in-through-the-provider-only.md)) | the account is deleted | gone |
| `credentials` | hash of the password; secret of the authenticator app; when each was set and last used; wrong codes in a row | replaced or removed; an authenticator app that was never confirmed: 15 minutes | gone |
| `recovery_codes` | hashes of the recovery codes | the next set | gone |
| `second_factor_failures` | the times of wrong codes | 24 hours | gone |
| `second_factor_challenges` | the hash of an open second step | 5 minutes | gone |
| `passkeys` | public key, name, times, whether it is synced | removed | gone |
| `oidc_identities` | the account at an identity provider: its address, the number it has there, when it was linked and last used | unlinked | gone |
| `sessions` | hashes of the tokens, a random id for the list of the sessions, times, whether the login was with a password, a passkey or the provider; no address and no browser | the session ends: 8 hours without use, 7 days at most (the defaults of `STUFFCLOUD_SESSION_IDLE_MINUTES`, 5 minutes to 7 days, and `STUFFCLOUD_SESSION_ABSOLUTE_HOURS`, 1 hour to 90 days) | gone |
| `account_limits` | limits an admin set for this account alone (how many sites, how much storage, how large a site can be), when they were set | the admin takes them away | gone |
| `factor_times` | how much of the time for setting up a second factor is used up, when it ran out, and whether a mail reminded of it ([ADR 0080](adr/0080-a-deadline-for-the-second-factor.md)); the copy leaves it out, the page of the second factor shows until when there is time | the account lacked no factor that the server asks for as long as that time, or an admin released it | gone |
| `api_tokens` | name, first 12 characters, hash, scopes, times | revoked or expired | gone, with the tokens they made |
| `password_resets` | the hash of the link | used, or 60 minutes | gone, also those an admin made for others |
| `invitations` | the hash of the link; the address it is for | used, or its end (30 days at most) | gone: those the account made and those for its address, whoever made them; only an admin sees in the answer that others had made some |
| `sign_in_changes` | the last five changes of each kind to the ways to log in | newer ones | gone |
| `sites` | address and visibility of its sites, whether it chose the name, times (made, changed, first published, and the end of the hold when it took the name back), its state, its end, how much its files use, and the hash of its password, if it has one, with a random number that changes with every password. The copy says only whether there is one | the site is deleted, by somebody or some days after its end (`lifetimes`); the password: replaced or removed | gone |
| `site_drafts` | for a new version of a site: when it was started and changed, how much its files use, and while it is being published the end chosen for the site and who began it (the numbers of the account and its token, or that it came through the edit link, as in `audit_log`); for a text also its title, the names and languages of its files and whether pictures are wanted, for the moment until it is published | published or dropped | gone |
| `site_removals` | the name of a deleted site whose files are not gone yet, the number of a draft | the files are gone | the name stays until then, without the account: nobody gets the address with the old files. After that it leaves the file of the database too, as after a deletion (below) |
| `site_texts` | for a site that is a text: its title, the names and languages of its files in their order, whether its owner wants its pictures shown and whether it can be read once. After somebody read such a text only the time of it is there, and whether that is presumed, without a word about who it was. Whether nobody knows it is there too, after a restore. The content is in the files of the site. Next to it, not in the copy: which version of the app wrote the page, whether that page has pictures, when it failed to write it again, and for one that can be read once a random number, and when its files go | the site gets another text or files instead, or is deleted. Title and names of a text that can be read once: it was read | gone |
| `site_edit_links` | for a text with an edit link: the hash of the secret in the link, and when it was made. The copy says only since when there is one. Who has the link, and who changed the text with it, is stored nowhere | the link is withdrawn or replaced, or the text is stored as one that can be read once, or the site gets files instead of its text or is deleted | gone |
| `hosting_periods` | for a site that the account may not host any more where it is ([ADR 0078](adr/0078-sites-without-the-right-to-host.md)): since when, whether a change of the zone or of the role did it, and when the site goes offline. Next to it, not in the copy: how many of the seven days were used up before, whether the mail about it was sent, and for a while when the right came back | the account had the right again for seven days, or the site is deleted | gone |
| `report_cases` | that a site of it was reported ([ADR 0082](adr/0082-reports-about-sites.md)): the address of the site, when it was reported first and last, what a moderator did about it and noted, and when and why a moderator disabled the account because of it ([ADR 0084](adr/0084-moderation-and-blocklist.md)). The copy leaves it out: it says what others think of the site, and who handles it is for the moderators | 183 days after a moderator handled it, earlier when there are very many; an open one until then | gone |
| `site_reports` | the reports themselves: a reason, what somebody wrote, when, a random number, and how many more had this reason. Nothing about who sent it. The copy leaves them out, because they are the words of others | as `report_cases` | gone |
| `judged_sites` | that the content of a site has to go on the blocklist, or may have to because it was deleted while a report waited: its address, a reason and the hashes of its files ([ADR 0084](adr/0084-moderation-and-blocklist.md)). The copy leaves it out, as `report_cases` | seconds after a moderator decided; an undecided one goes with its report | gone; one that is decided goes a moment later. What is on the blocklist by then stays there: hashes of files and the address of the site in a reason, no account |
| `site_blocks` | for a site that a moderator took offline: since when, the message of the moderator to the owner, and the appeal of the owner with its time. In the copy with the site. What moderators note about it for each other is there too, and the copy leaves it out | a moderator releases it, or the site is deleted | gone |
| `site_name_holds` | the chosen names of its deleted sites that were published for a day or longer, kept for it alone. The name of a site that was blocked, or deleted while a report about it waited, is there without the account and not in the copy: nobody can take it ([ADR 0082](adr/0082-reports-about-sites.md)), until a moderator closes the report without a finding ([ADR 0084](adr/0084-moderation-and-blocklist.md)) | 90 days after the site | the name stays to its end, without the account: nobody can take the address over; an admin can release it earlier; the answer counts these names (`held_names`) |
| `zone_hosters` | the zones that name it among those who may host | taken from the list | gone |
| `audit_log` | what was done and when, with the number of the account, or that of the site for a change through its edit link (not in the copy); the address of a held name that an admin released | 365 days (`STUFFCLOUD_AUDIT_RETENTION_DAYS`, 90 to 3650) | stays until then; the number leads to nobody any more |
| `app_addresses` | nothing; the addresses the app had | | |
| `edge_file` | nothing; random numbers that say which file of `edge` was made from this database, and whether the app deleted it | | |
| `instance_state` | nothing | | |
| `plain_text_traces` | nothing | | |
| `resources` | nothing; the settings of the instance | | |
| `schema_migrations` | nothing | | |
| `secrets` | nothing; secrets of the settings, encrypted | | |
| `site_keys` | nothing; for a site that somebody made without an account the hash of its key, and when it was made ([ADR 0083](adr/0083-sites-without-an-account.md)) | | |
| `zone_reserved_names` | nothing | | |
| `zones` | nothing; the settings of the zones | | |

What is over is removed every 10 minutes.

## Outside the tables

| Where | What | Until |
|---|---|---|
| Memory of the app | client addresses: failed logins 1 hour, registrations and requests for a reset link 6 hours; up to 16 addresses an account logged in from, 30 days | those times, a restart, or for the known addresses the deletion |
| Memory of the app | an open login through the provider; name, address and number there of a person who still has to choose a login name | 10 minutes, or the deletion |
| Memory of the app | how often a copy of the account was asked for | 6 hours after the last one, or the deletion |
| Memory of the app | counts per account: failed logins, also under a hash of the name that was typed; failed confirmations in a session; codes that could not be checked; started set-ups of an authenticator app | 1 hour after the last one, or the deletion |
| Memory of the app | open passkey sign-ins, set-ups and confirmations: a random number, and the account where it is known | 5 minutes, used, or the deletion |
| Memory of the app | when a failed login or a refused request of the account was last written to the audit log; the pace of each API token. Numbers only | they mean nothing after a minute, and go when the table needs the place, or with a restart |
| Memory of the app | hash of the address of a deleted account, so that nobody can have mails sent to it again and again | 24 hours |
| The last mail | says that the account was deleted and, when there are some to look at, that service accounts stay; its address is only in memory after the deletion | delivered, or 22 minutes |
| Free space of the database file, write-ahead log | old pages | rewritten about 10 minutes after a deletion, or after a text was read that could be read once, while the app runs, and again after the files of its sites are gone or a held name of it is free, or 10 minutes after its next start. The file is rebuilt at most once an hour, so it is up to about 70 minutes when another account was deleted shortly before. Later while another program reads the database (the app warns in its log) or when the rebuild fails, for example on a full disk |
| A temporary file next to the database | a copy of the database while it is rebuilt | seconds; on Linux it has no name, so a crash leaves none |
| The disk below | the file system and an SSD can keep old blocks | nothing the app can do: encrypt the disk |
| **Files of its sites** (`STUFFCLOUD_SITES_DIR`) | what it uploaded, published or not. They are in the copy with `files=true` | the version is replaced or dropped, or the site is deleted; the app then deletes them, normally within two minutes. So it does with a text that could be read once and was read. A new version that nobody touches is dropped after 7 days. The same after the deletion of the account. While the storage cannot be used they stay, and go when it can be used again. While hosting is switched off they stay, and with them [the account](#while-hosting-is-switched-off). Files of accounts that were deleted before go when it is on again; `stuffcloud_site_removals_waiting` counts what waits |
| The file of `edge` (`edge.sqlite3` in `STUFFCLOUD_EDGE_DIR`, ADR 0063) | for each site with a password that is online: its address, whether it is public, the hash of its password; the same for each text that can be read once, with its random number while nobody has read it. No account | the site goes offline or is deleted, or its password is replaced or removed: `app` replaces the file before it answers. Deleting an account does the same for all of its sites |
| The reports of `edge` (`STUFFCLOUD_EDGE_REPORTS_DIR`, ADR 0082) | a file for each report about a site: the address of the site, a reason, what somebody wrote and the time. Nothing about who sent it | the app has taken it over, a few seconds later; while the app is stopped, until it starts |
| Memory of `edge` | how often a client address reported a site: a keyed hash of the address or of its network, and counts | at most ten minutes after the pace is over, which takes up to two hours after the last report; or a restart |
| The marks of `edge` (`STUFFCLOUD_EDGE_MARKS_DIR`, ADR 0074) | an empty file for each text that was read, with its random number as the name. Its time says when. Nothing about who | the app has noted it, a few seconds later; while the app is stopped, until it starts |
| Memory of the app | how fast the account makes sites, and how many uploads and copies with files it has running. Numbers only | they mean nothing after 20 minutes; the uploads and copies, until they end |
| Server log | no login name, no address of an account, no name of a site or file. One exception: a publish that the operator has to repair is written with the directory of the site | the operator's rules |
| **Backups** | the whole account as it was | **the operator's rules: a deletion does not reach them** |

A backup that is restored brings a deleted account back. Whoever restores one deletes the account again: `user.deleted` in the
newer audit log names the numbers, and `id` in `stuffcloud-app user get <login>` is the number of an account.

## A new table or column

1. Add it to `TABLES`, with what the export does with each column.
2. A row of an account refers to `users (id)` with `ON DELETE CASCADE`, or `erase` in `crates/db/src/account_deletion.rs`
   deletes it. Files are removed by a job that `erase` writes down in the same transaction.
3. Extend `AccountData` and the document in `crates/app/src/account_data.rs`, and this page.
4. Give the account of the tests (`fill`) a row of it.
5. Say it on the privacy page, in both languages ([PRIVACY-AND-LEGAL.md](PRIVACY-AND-LEGAL.md#for-developers)).

Each step that is missing fails a test, with these exceptions that only a review finds:

- A new table without a reference to `users`, with every column marked `Instance`, although it does hold something about a person.
- Something about a person in a field that exists already: the `body` of `resources`, a new `kind` of `credentials`, a new name in
  `instance_state`.
- The privacy page: a new table fails its test, a new column does not.
