# ADR 0045: A copy of an account, and its deletion

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#41](https://github.com/Mozra-the-great/stuffcloud/issues/41) (A-11)
- Fills the open point "deleting an account" of [ADR 0033](0033-account-administration.md)

## Context

- A person has to get what is stored about them, and to have it deleted, without waiting for the operator.
- Both are what a thief with a copied session wants most: everything in one file, or damage that nobody can undo.
- Sites, builder projects and files do not exist yet. Whoever adds them must not be able to forget this.
- The audit log is append-only ([ADR 0035](0035-reading-the-audit-log.md)) and names accounts by their number.

## Decision

1. **One list of every column** (`TABLES` in `crates/db/src/account_data.rs`) says what the copy does with it and which rows are an
   account's. Tests compare it with the schema, with the copy, with what is left after a deletion and with
   [ACCOUNT-DATA.md](../ACCOUNT-DATA.md), the page for people. A new table fails them until it has an answer.
2. **The copy is one JSON document**, not a ZIP. Today there are no files, so an archive would hold one document and add a dependency. When
   sites exist, a ZIP with this document in it is a second format of the same route; `format` numbers the document.
3. **What is in it**: everything about the account, except what proves who somebody is, numbers only the app can use, and what is about
   others. An event of the audit log says "somebody else", not who, and never which other thing it was about.
4. **It is sent while it is read.** Only the audit log has no bound; it is read page by page, each when the client took the one
   before. Nothing is written to a disk. A copy that fails on the way, or whose client takes nothing for 30 seconds, breaks off as a
   transfer, so it never looks whole.
5. **Both need a session that was just confirmed**, never a token: `POST /api/v1/account/export` (six at once, then one a minute to one an
   hour) and `DELETE /api/v1/account`. The copy has an audit row, `user.exported`.
6. **An admin deletes** with `DELETE /api/v1/admin/users/{login}`, by the rules of ADR 0033: a step-up, `If-Match`, not the own account, and
   the last usable admin stays, whoever asks. The operator has `stuffcloud-app user delete` and `user export`. An admin has no
   export of another person over the API: a session that leaks would carry everybody away.
7. **All of it goes in one transaction**: the account, its sessions, credentials, codes, passkeys, links and notices, its tokens and
   everything they made, also for others, the invitations and reset links it made, and the invitations for its address.
   Service accounts are nobody's and stay; the answer names those to look at, as for a demotion. A dry run gives the same answer.
8. **Audit rows stay as they are.** They hold a number, and the deletion takes the only place that leads from the number to a person; a number
   is never given again. Rewriting them would need a way to change the log, which is what an intruder wants, and the rows of an
   admin who was deleted are the ones somebody will look for. They go with the retention of the log.
9. **The login name is free at once.** To keep it taken the app would have to keep it, and a hash of a name is easy to guess. Nothing
   hangs on a name: rows and tokens refer to the number, the `ETag` of an account now contains it, and the process
   forgets the client addresses it knew for the name.
10. **One last mail** says that it is done, in both languages, without a link that acts. Its address is in memory only. An address nobody
    confirmed can be somebody else's, so it gets three such mails a day at most; the count is kept under a hash. Any other mail
    that waits for a retry is dropped when its account is gone.
11. **The files are cleaned too**: `secure_delete` overwrites rows, and within ten minutes the app rebuilds the database file and empties the
    write-ahead log. It counts deletions, so a clean-up that a reader or a restart held up is made later.

## What remains

- **Backups keep the account**, and a restored one brings it back. The operator deletes it again; ACCOUNT-DATA.md says how.
- **A number can be linked by who wrote it down before**: an admin's notes, or a backup. That is why the log has an end.
- The host command is another process. It sends no mail, and the running app keeps the client addresses it knew for the old name until it
  restarts, or 30 days: whoever takes the name gets a softer limit for logins from those addresses, nothing else.
- The rebuild needs free space of the size of the database for a moment and holds up other writes; it runs only after a deletion.
- An admin can delete a person without asking them. The person gets the last mail and nothing can bring the account back; disabling is the
  way that can be undone.
- Nothing waits before a deletion. A period in which it could be undone would keep all data for that time; the step-up and the dry
  run are the protection.

## Alternatives considered

- **Marking the account as deleted**: every query would have to know the mark, and the data would still be there. Rejected.
- **Replacing the number in the audit rows by a random one**: breaks the line from one event to the next, needs an update of an append-only
  table, and hides nothing more, because the number leads nowhere already. Rejected.
- **Building the copy as a file and sending a link**: a second place with everything in it, with an end, a clean-up and a secret of its own.
  Rejected.

## Addendum: what a deletion costs the others, and whom its answer tells what (2026-12-24, #438)

**The rebuild (decision 11).** It is needed: with `secure_delete` and an emptied log, but without `VACUUM`, a test database of 66 MB still
had 17 deleted names in it, because SQLite leaves copies of rows when it moves them. What it costs was measured (SQLite 3.46, one
developer machine):

| Database | Everybody waits | Most memory, copy in memory | Most memory, copy in a file |
|---|---|---|---|
| 63 MB | 0.3 s | 84 MB | 19 MB |
| 293 MB | 1.2 s | 333 MB | 19 MB |

Reads wait too, not only writes as "What remains" says: there is one connection, and the rebuild holds it, about four seconds for
each GB. A second connection would not help, because writes would run into the lock of the rebuild and fail. So:

- **The copy is a file next to the database**, the one place where the container can write. It has the same content as the database, is
  readable for the same user only, and has no name on Linux. For the moment of the rebuild the disk needs up to twice the size
  of the database: the copy, and the write-ahead log.
- **At most one rebuild an hour**, for all deletions since the last one. With open sign-up anybody can delete accounts, and before this
  each could cost everybody a rebuild every ten minutes. The start is written down first, so a rebuild that fails or ends the process waits too.
- **So the traces leave the file later in one case**: about ten minutes after a deletion as before, but up to about 70 when the file was
  rebuilt shortly before. That they leave it stays promised. A shorter pause protects less, and a longer one makes "deleted" less true.
- **When another program reads the database**, the log cannot be emptied. The rebuild is done then, so only the log is tried again every ten
  minutes, and each time a warning says so: only the operator can end the other program.

**Invitations for the address (decision 7).** Nobody confirms the address of an account. Whoever signs up with that of an
invited person could read in the dry run that there is an invitation, and take it back by deleting the account.

- **The owner's answer does not count them** any more. An admin and the operator see them.
- **They still go.** The person who deletes the account is, as a rule, the owner of the address, and it would stay stored for up to 30
  days after "everything is gone", with a link that lets its reader in again. The harm of the other case is small: it needs open sign-up,
  where nobody needs an invitation to register, or an invitation of one's own; the invitation cannot be accepted anyway while the
  account has the address; the audit log has a row `invitation.revoked`; and an admin invites again.
- *Keeping them and telling the admin* was weighed: a mail or a notice about somebody who wanted to be forgotten. Rejected.
- Once addresses are confirmed, only a confirmed one should take invitations of others along.

**A login that is still running** when its account is deleted made its client address known under the old name afterwards. Now no login
that began before a deletion makes an address known, whoever's it is: which account was deleted is not kept, and the
next login makes up for it. The limit for the host command under "What remains" stays.

**The `ETag` of a service account** contains its number too, as that of a person does (decision 9).

## Addendum: what the last mail says about service accounts (2026-12-24, #445)

Somebody in the session of an admin can make or wake a token of a service account and delete the admin at once. The token stays, and the
notice about it went with the account before it was sent. The last mail said "with everything stored about it", and only the answer to the
deletion, which the intruder reads, named the service accounts.

- **The last mail (decision 10) says that service accounts and their API tokens stay** and that an admin should look at them. It says so when
  the answer names some (`service_accounts_to_check`), and when a notice about a token of a service account was still to be sent: that token may
  do no more than the role `user` allows, and its account is then not in the answer. The mail gives no names, because somebody else may
  read the mailbox.
- **So does a deletion by an admin.** The one who deletes may be the intruder, and the notice is lost the same way.
- **The server log warns** in both cases, also when the account had no address or no mail goes out, with a number and no name.
- **The host command needs neither.** The operator reads the answer on the machine itself, with the names. It sends no mail, as before.
- *Sending the notice after the deletion* was weighed: it would keep the address and the name of a deleted account for up to an hour. Rejected.

## Addendum: which account is deleted (2026-12-24, #453)

`DELETE /api/v1/account` names nobody in its path: it deletes the account of the session. All tabs of a browser share one session, so
between the question "delete alice?" and the confirmation another tab can sign in as bob. The browser client repeated a write whose CSRF token
was refused with the token of the session there is now, and bob was deleted if he had signed in within the last five minutes. Two locks now, each
enough on its own:

- **The request says which account it means.** The dry run answers with the `ETag` of the account, also as `etag` in the body,
  because a proxy that compresses may change the header. The deletion needs it as `If-Match`: without it, or with `*`, `428`
  (`precondition-required`); a tag of another account, `412`. Nothing is deleted or signed out then. No other resource requires
  `If-Match`: they have their key in the path, here the tag is the key.
- **The client does not repeat a write for another account** ([ADR 0028](0028-session-in-the-browser.md), addendum). This covers every
  other write too, which the server cannot tell apart.

**The tag is the one of the account in the admin area**: its number, login name, role and state. So it differs between two accounts that
are the same in everything else, and between an account and a later one with its name.

**It does not change with what goes along.** Sessions, links and tokens end by themselves and a login elsewhere adds a row, so
a tag of all that would refuse deletions for reasons nobody can see. The person wants everything gone, and what came since the question is
theirs as well. Another role or state does change it: an admin who goes leaves service accounts to look at, so the question is a different one.
The page then asks anew, with the list of now.

**The host command** names the account by its login name and needs no tag. So does an admin over the API, where `If-Match` stays optional.

## Addendum: the files of the sites (2026-12-25, #49)

An account can have sites now, and their files are as personal as the rest.

- **The copy has them**: `POST /api/v1/account/export?files=true` gives a ZIP archive with the files of every site, published or not, and with the
  document of decision 1 in it. The web page asks for that one. Without `files=true` the answer is the document alone, as before, and says
  that the files are not in it. How it is made, its limits and what happens when something fails: [ADR 0058](0058-the-copy-of-an-account-has-the-files-of-its-sites.md).
- **The deletion takes them**: it writes down each site and each new version in the transaction that deletes the account, takes the sites off the web, and wakes
  the task that deletes files. A crash, a disk that is away or an upload that is still running only make it later. Nobody gets the name of a site before its files
  are gone from there.
- **The traces**: the note about a deleted site has its name, without the account, until its files are gone. That is after the clean-up of decision 11 as a rule, so the
  last such note asks for another one, and so does the end of a held name. The limit of one rebuild an hour stays.

## Addendum: no account goes whose files nobody would delete (2026-12-25, #527)

Decided by the owner. While `STUFFCLOUD_SITES_DIR` is not set, nobody deletes files. An account could be deleted all the same, and its files stayed on the disk, perhaps
for ever, with nobody left who could ask for them.

- **While hosting is switched off, an account that has files stays**: `409`, `site-files-remain`, for its owner, for an admin and on the host, also for a dry run. The answer
  says what helps. Nothing changes, and the session goes on.
- **What counts as files is what the deletion would write down for removal.** The transaction of the deletion writes its notes for the store keeper (`site_removals`), looks whether any has
  the number of the account, and is given up if so. So there is no second rule that could disagree with the first, and nothing slips in between. It
  is known from the database alone and errs on the safe side: a site that was ever published counts, and so do a new version without a file and a site that cannot be read. A site that is only a name does not.
- **Deleting the sites first is no way around.** Their files wait with the number of the account until they are gone.
- **The other rules come first** (step-up, `If-Match`, own account, last admin). The person can do something about them; this one needs the operator.
- **A service account** is not deleted while it has sites (ADR 0052). Now it also stays while files of its deleted sites wait and hosting is off.
- **Only switched off counts.** A storage that is configured and cannot be used at the moment makes the removal later, as before: it is tried every minute.
- **Each request looks at the setting**, not only the dry run. It is fixed for the life of a process, so when hosting is switched off between the question and the answer, the
  new process refuses. When it is switched off after the deletion and before the files are gone, they wait and are counted, as before this. The same holds
  for up to two minutes after that: the store keeps removed files for 10 seconds, and then the next pass deletes them.
- **The host command goes by its own variables.** The app does not write its setting into the database, because a value from the last start says nothing about the next one. Without the variable the
  command refuses, which is the safe side. With one that the app does not have, it deletes the account and the files wait.
- **The way out is to switch hosting on once**, also when the files are lost: with an empty directory that the operator hands over (ADR 0057, second addendum). The steps are in
  [ACCOUNT-DATA.md](../ACCOUNT-DATA.md#while-hosting-is-switched-off). There is no switch that says "the files are gone": it would be believed when it is wrong.
- **What was left behind before this** still goes when hosting is on again.

What it costs: a person cannot have their account deleted until the operator acts. An operator who switches hosting off for good deletes the sites and their files first.

Alternatives: counting the bytes and files in the rows (an upload that was cut off leaves them wrong, and a dropped version has none); asking the disk (it is what is
missing); deleting everything but the login name (then the person would believe that all of it is gone).
