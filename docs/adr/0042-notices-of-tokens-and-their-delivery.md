# ADR 0042: Notices of API tokens, and notices that nobody else can delay

- Status: Partly superseded by [ADR 0046](0046-waking-tokens-is-widening-them.md): tokens of service accounts have kinds of their own
  (decision 1), a token that wakes others is told (decision 2), and a notice is marked when its attempt starts (decision 4)
- Date: 2026-12-23
- Decided in: issue [#415](https://github.com/Mozra-the-great/stuffcloud/issues/415), after the security review of #361 and #400
- Supersedes in part [ADR 0040](0040-notices-of-sign-in-changes.md) (decisions 1, 7 and 8: what is told, how a notice is
  delivered) and [ADR 0015](0015-optional-mailer.md) (decision 4: the places of the mails); adds to
  [ADR 0031](0031-passkeys.md) what a rename and the last second factor need

## Context

- An API token is no way to sign in, but it is a lasting way in: it survives a password change and "sign out everywhere". Somebody
  with a copied session that was just confirmed could make one, and the owner was not told.
- A notice kept its place among 32 while it waited for a retry (21 minutes in all). A few accounts with addresses at a domain
  that does not exist, at a relay that answers 4xx for them, could delay the notices of everybody by hours.
- A passkey could be renamed without a step-up, also by a token: a thief swaps two names, and the owner removes the wrong one.
- A passkey that cannot be used here (another address, another algorithm) keeps the second step on. With the last usable factor gone
  and no recovery code left, the login asked for a code that did not exist.

## Decision

1. **Tokens are told** as two more kinds with the limits of ADR 0040: `api_token_created`, and `api_token_changed` for a new secret, more
   scopes or a later end. Fewer scopes or an earlier end are no news. The row is written in the transaction of the write.
2. **Who is told**: the person whose session did it, also when an admin makes a token for a service account, because it is their session that
   may be a copy; and the owner, when the operator does it on the host for a person. **A token that makes, rotates or changes
   tokens tells nobody**: all it makes lies within it and is revoked with it, so there is no way in the owner was not told of, and automation
   would flood the mailbox.
3. **The advice is complete**: remove unknown passkeys, turn off an unknown app, renew the recovery codes, change the password,
   sign out everywhere; and a new password set with a reset link revokes every token of the account.
4. **A change waits in the database for its retry** (`failures`, `next_at`), not in the process. A place is held during an attempt only.
   An attempt marks the row first, in one write transaction: two processes never make the same attempt, and one that a crash
   cut short is made again after 20 minutes.
5. **The accounts take turns**: each round takes the oldest due change of every account before the second one of any.
6. **Places by sort**: reset links (which strangers can ask for) and notices have a queue and connections of their own, two for first
   attempts and one for retries each. So neither sort and no retry can keep a first attempt waiting.
7. **What cannot wait in the database** (a reset mail has a token that is stored only as a hash) waits in memory, in 256 places a sort, one an
   account. When they are full, the mail that failed most often gives way: addresses that never work lose to those that just failed once.
8. **While mail is not set up, or its stored password does not open, a change stays due**, for at most an hour after it happened.
9. **Renaming a passkey needs a fresh step-up**, like adding and removing one, so no API token can. The list shows the time next to the
   date.
10. **The last factor that can pass the second step stays** while an unusable passkey keeps that step on and no recovery code is left:
    `409 last-second-factor` for the removal of the passkey or the app. New codes, or the removal of the unusable passkey, clear the way.

## What remains

- **An admin with a step-up can still lose a mail**: whoever may write the `smtp` group can point it at a server that takes the mail and
  drops it, or refuses it for good. Breaking it for a moment no longer does. The row stays on the account page and the write of the
  group is in the audit log.
- **A mail can arrive twice**: when the process stops between the delivery and the note of it, or when that note cannot be written.
- A slow relay slows everybody: the places bound how many mails wait for it, not how long it takes. The rounds are every 10 seconds, so a
  retry comes up to that much later than its schedule.
- A mail that only waits in memory can lose its retry to 256 other accounts. Its first attempt cannot, and the person asks again.
- Recovery codes can still be used up while the only passkey left is unusable. The account is then signed in and shows that none is left.

## Consequences

- A person looks at their tokens with the API or asks the operator until the page for them exists (#418).
- Up to 30 mails an hour for an account instead of 24, and still three of a kind.
- Migration 20 adds two columns.

## Alternatives considered

- **More places, or a shorter schedule**: only moves the number of accounts it takes. Rejected.
- **A place per account in memory for notices too**: has to drop somebody when it is full; the database already has the rows. Rejected.
- **Telling the owner of tokens made by a token**: see decision 2. Rejected.
- **Letting a password change revoke the tokens**: breaks every automation at each change; the reset link is the answer to a lost
  account. Rejected.
- **Warning instead of refusing in decision 10**: the API has no way to ask back, and the way out is one request. Rejected.

## Addendum: the page of the own tokens (2026-12-24, #418)

The page exists: `/account/tokens`. The hint on the account page links to it, and the mail names the link ("Manage API tokens"). Decision 3 gets
one more step, before the change of the password: revoke every API token you do not know. The mail still says that only a password set with a reset link
revokes them all, for somebody who cannot sign in.

## Links

- `crates/core/src/sign_in_change.rs`, `crates/db/src/sign_in_changes.rs`, `crates/db/migrations/0020_notice_retries.sql`,
  `crates/db/src/tokens.rs`, `crates/db/src/passkeys.rs`, `crates/app/src/mail.rs`, `crates/app/src/mail_waiting.rs`
