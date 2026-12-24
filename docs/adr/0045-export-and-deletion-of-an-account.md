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
