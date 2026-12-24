# ADR 0040: The owner of an account is told when a way to log in to it changes

- Status: Partly superseded by [ADR 0042](0042-notices-of-tokens-and-their-delivery.md): API tokens are told too (decision 1), and how a
  notice is delivered and retried (decisions 7 and 8)
- Date: 2026-12-23
- Decided in: issue [#361](https://github.com/Mozra-the-great/stuffcloud/issues/361)
- Follows [ADR 0015](0015-optional-mailer.md) (mail is optional), [ADR 0020](0020-second-factor-and-step-up.md),
  [ADR 0031](0031-passkeys.md) and [ADR 0035](0035-audit-log.md) (the audit log is for admins)

## Context

Somebody with a copied session and the password can add a passkey and has a way in that survives a password reset
(ADR 0031). The owner saw it only if they happened to open the page of their passkeys. The audit log has the row, but it is for
admins, names internal ids and is purged by age.

## Decision

1. **What counts**: a passkey added or removed, the authenticator app on or off, the recovery codes renewed, the password
   changed or reset with a link, and the operator's `2fa-reset`. An enrolment nobody confirmed, a dry run and a refusal change
   nothing and are not told.
2. **A table of its own**, `sign_in_changes`: account, kind, time. The row is written **in the transaction of the change**, so there is
   none without the other. The owner may see what and when; no name of a passkey, session or client address, because the server
   either does not store it or it is not needed to recognise one's own change.
3. **The newest five of each kind stay**, and those mailed within the last hour. The limit is per kind: somebody who repeats
   a harmless change pushes nothing else out. So the table needs no purge.
4. **The owner reads it** with `GET /api/v1/account/sign-in-changes` (`account:read`) and on the account page, one line per kind.
   `stuffcloud-app sign-in-changes <login>` shows the same document to an operator somebody asks for help. The page shows it always,
   not only without mail: a mail can be lost, or deleted by whoever also reads the mailbox.
5. **A mail** goes to the stored address, in German and English: what, when, and what to do if it was somebody else. It has
   no secret, and no link but the address of the app without a path, so a forged copy of it teaches nobody to click.
6. **At most three mails per account, kind and hour**, decided in the same transaction. The third says that it is the last for now, and
   where the rest is. See below.
7. **The mailer looks for due rows every 10 seconds**, and gives them places of their own. They do not go through the queue
   of ADR 0015: strangers fill that one by asking for reset links, and a full queue drops what comes. A row is no secret, so the
   database can hold it, a restart loses none that waits, and a change made by a command on the host is mailed too.
8. **The change waits for nothing.** A mail that fails is retried like every mail and then given up; one that was taken when
   the process stops is lost. The list is what counts.

## Can somebody swallow the mail that matters?

- **By making noise first**: no. Each kind has its own three mails, and no other kind uses them up.
- **By repeating the same change**: the first three are mailed, and the third announces the silence. To keep "a passkey was
  added" quiet they have to add passkeys, which is what the owner is then told.
- **By waiting for the owner**: an owner who adds three passkeys within an hour gets no mail about a fourth in that hour. The third mail
  says so, and the page lists it.
- **By filling the queue or slowing the mail server**: the queue is not used. 32 notices are handled at a time and four mails of any
  sort talk to the server at once, so many accounts can delay a notice, not drop it.
- **By changing the address**: there is no way to change the address of an account yet. Whoever builds one mails the old address.
- **By reading the mailbox**: yes. Mail cannot help against that; the page still shows it.

In the worst case that is 24 mails in an hour, three of each kind, and all but the password reset and the operator's reset need the
password or a passkey at hand.

## Consequences

Positive
- A copied session cannot add a lasting way in unnoticed, and the owner can check without an admin.

Negative
- A notice can come up to 10 seconds late, and later while the server defers. The text therefore says when the change was.
- Changes from before this version are not listed.
- New API tokens are no way to log in and are not told, but they outlive a password change. The text says so.

## Alternatives considered

- **Read the audit log for the owner**: it is purged by age, its rows about passkeys name the passkey and not the account, and every
  new kind of row would have to be judged again for what an owner may see. Rejected.
- **One limit per account**: simple, and an attacker uses it up with changes that look harmless. Rejected.
- **No limit**: the owner's mailbox can be flooded until they stop reading. Rejected.
- **A call to the mailer in every handler**: one more thing to forget, and nothing for the commands on the host. Rejected.
- **A link that undoes the change**: a one-time secret in a mail that can take a second factor away. Rejected.

## Links

- `crates/core/src/sign_in_change.rs`, `crates/core/src/mail.rs`, `crates/db/src/sign_in_changes.rs`,
  `crates/db/migrations/0019_sign_in_changes.sql`, `crates/app/src/sign_in_changes.rs`, `crates/app/src/mail.rs`,
  `web/apps/web/src/account/sign-in-changes.ts`
