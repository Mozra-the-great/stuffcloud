# ADR 0069: The edit link of a text

- Status: Accepted
- Date: 2026-12-26
- Decided in: issue [#51](https://github.com/Mozra-the-great/stuffcloud/issues/51), part 3 (SPEC 8.1)
- Solves the open point "who else may change a text" of [ADR 0067](0067-texts-as-sites.md). Follows [ADR 0030](0030-link-secrets-and-password-pages.md) for the secret in the
  browser, with one difference (decision 3)

## Context

- An owner wants somebody without an account to correct a text. Until now only the owner could change one.
- Such a link is a key. It ends up in chats, mails and notes, and whoever finds it there has the same rights as the person it was meant for.
- Unlike the secret of an invitation or of a reset, it is used many times: to read, to save, to save again.
- What is counted per account today (places, pace, storage) has nobody to count for when the caller has no account.
- Texts without an account come with [#54](https://github.com/Mozra-the-great/stuffcloud/issues/54), and will need a way for their author to change them.

## Decision

1. **A text can be changed by its owner only, until the owner makes an edit link.** Whether there is a link *is* the edit mode; there is no second field that could contradict it. A text has one link at most.
   - `POST /api/v1/sites/{domain}/{name}/text/edit-link` makes one, or replaces the one there is, which ends at once. `DELETE` withdraws it. Both need what every write of the site needs, take `If-Match` with the
     tag of the site, and know `?dry_run=true`. Making has the pace of writes; **withdrawing has none**, so nothing stands in the way of an owner who closes a leak.
     **Every change through the link changes the tag of the site.** So the web page and the command line send no `If-Match` with either of them: whoever has the link could keep the owner from ending it by changing the text again and again. Of two
     links that somebody makes in two tabs the later one holds.
   - `meta.text.edit_link_since` says since when there is one. The link itself is in the answer that made it and never again.
2. **The secret has 32 random bytes, and the database has only its SHA-256** (table `site_edit_links`). The row belongs to the site, not to an account, and goes with the site. So #54 can give a text without an
   owner a link in the same way. **Until then a link of such a text opens nothing**: whose limits it would count for is not decided, and this ADR opens no way to make a text without an account.
3. **The link is `/edit#text=<secret>`, and the page sends the secret in the header `Authorization: EditLink <secret>`.** The page takes the fragment out of the address first and keeps the secret in memory (ADR 0030).
   - The secrets of ADR 0030 go into a body. This one cannot: a `GET` has none, and with a `PUT` the server would have to take megabytes from a stranger before it knows whether the link is one.
   - An address would be in the log of every proxy. Of the headers, `Authorization` is the one that proxies leave out of their logs by default; a header with a name of our own they would write down. The app logs no headers.
   - The scheme has its own name, so that a link is never taken for an API token, nor the other way round.
4. **The CSRF check stays.** Only a well-formed `Bearer` skips it (ADR 0005). It comes before the link is looked up. The session cookie of the browser counts for nothing in these two requests: whoever is signed in and
   opens a link has the rights of the link. A program fetches a CSRF token with `GET /api/v1/auth/session` first.
5. **`GET` and `PUT /api/v1/edit-link/text` are all that a link can do.** The path does not name the site. The body has the title and the files, with their names and languages.
   - Everything else is refused: visibility, name, end, password, deletion, taking offline, another link. **So are pictures**: whether readers tell a foreign server their address is the decision of the owner
     ([ADR 0068](0068-pictures-in-texts.md)). The answer says whether they are shown, and a field `pictures` in the body is a `422`.
     **Where the owner has allowed them, whoever has the link chooses the pictures**, and so the server that learns the addresses of the readers. The page says so when it shows a link.
   - The page is written by the same renderer with the same limits, so what a link brings in is as harmless as what the owner writes. The test with the collection of attacks sends each of them through a link as well, and looks at the page, its headers and
     the raw files.
6. **Every failure of a link is the same `401`**: malformed, unknown, replaced, withdrawn, or of a text that is not there at the moment. The secret is compared by its hash in an index. There is no wait for wrong ones: 2^256 are not guessed, and a
   wait would only be a way to lock others out.
7. **A link opens a text only while the text is online**: published, not over, not taken offline by the owner or an admin, its zone switched on and still allowed for it, its owner not disabled. When the text is back, the link works again. **A link never brings one back and never
   moves its end.**
   - It is checked before the body is taken, and **again in every transaction that writes**. So once a link has ended, no change through it begins, even if its body or its files are there already.
   - **A change that is being published at that moment still appears.** The app finishes every publish by itself (ADR 0049), after a failure of the store maybe a while later. The withdrawal does not wait for it, or a slow publish would hold it up. Its answer has the
     version with the state `publishing`, and `/account/texts` says that a change still appears.
   - **The password of the site and an internal visibility are for its visitors, not for the link.** A link goes on reading and changing a text whose owner sets a password later, and an internal text can be read with it wherever the app can be reached. Who does not want that
     withdraws the link. The page says so when it shows a link.
8. **A change is based on the version that was read.** The `PUT` of a link needs `If-Match` with a tag; without one, or with `*`, it is `428`. Two people who edit do not overwrite each other: the second gets `412`, and the page keeps what was typed.
   - The tag is compared **before the body is read**, again when the request has the site for itself, and at last in the transaction that writes, which is the one that counts. So a request with an old tag takes neither a place nor the lock of the site, and does not keep the owner waiting. One with
     the current tag has the site for as long as the server needs for it, like one of the owner.
9. **The text counts for its owner; the places do not.** Storage and the limits of a text are those of the owner. The pace of writes, the places for bodies and answers, and the time in which they are held (ADR 0067, decision 5) are counted for *all links of one owner together*,
   apart from the owner's own. So whoever has a link can neither take the places of all, nor keep the owner from their own texts. Other links of the same owner share, which is the price of an owner who gives links away.
   - **So an account with a link has twice the places and twice the time.** Two such accounts can hold all places for bodies, where it takes four without links. One cap for both would bring the old numbers back, but then whoever has the link takes places of the owner.
   - **Among the requests that run at once (ADR 0070), those with a link are strangers.** There is no account behind them, and as requests of the owner they could take the 64 places that the owner has. They are texts: the pace of JSON bodies does not hold for them, so a large text on
     a slow line arrives, and none of them goes for another request. The links of one owner take few of the places of strangers: at most eight bodies in all are on their way (more only when the largest text is larger), as many answers as the server has places for, and four requests for each owner that wait for one, five seconds at most.
     **The waiting ones have a limit for all owners together as well**: 32 (`AnswerLimits::waiting_links`), and the next one gets a `429` at once. Without it about 45 to 50 accounts that work together could hold all 192 places of strangers with the links of their texts. Accounts wait in a line of their own, so links do not
     take from them. The price: while accounts that work together keep these 32, a link of somebody else has to try again when no answer is free at that moment.
     When the server is at work for 192 strangers at once, a link gets a `429` like any of them.
   - What the owner uses and may use is not told to the holder. A full account is "no room for this much", with the advice to ask whoever gave the link. **It can be found out all the same**: with `?dry_run=true` and texts of different sizes somebody can try how much still fits, within the pace of writes.
10. **The audit log says what was done with a link, not by whom**: the actor is `site:<number>/edit-link`. No address of the client and nothing of the secret is kept. `site.edit_link_set` and `site.edit_link_removed` are the owner's.
11. **The copy of an account says since when a text has a link**, not which one. With the account go its sites, and with a site its link.
12. **The command line** has `site set-edit-link <id>` and `site remove-edit-link <id>` for the operator of the host. The routes for admins do not make links: an admin has no business in the texts of others, and interrupts a link by taking the text offline. **That does not end it**: the owner can put the text up again, and then the link works again. Only the owner and the operator of the host withdraw it.
13. **The web pages**: `/account/texts` lists the own texts, makes, replaces and withdraws links and shows a new one once. `/edit` is the page of whoever has a link. After an answer that was lost it reads the text again and says what became of the change.

## Consequences

- Positive: a link can be given to somebody without an account, and ended with one click. Nothing about the person is stored.
- Positive: #54 has what it needs: a link without an account behind it.
- Negative: **a link is as safe as the place where it is kept.** Who has it can empty the text. There are no older versions of a text to go back to.
- Negative: the page takes the secret out of the address first, but **the history of the browser may keep the address with which the page was opened**. Nobody has reproduced that; it depends on the browser. On a shared computer the history should be cleared, or the link replaced afterwards.
- Negative: nobody can be told apart. With one link for five people, the log says "the link".
- Negative: changing the password and revoking the API token that made a link end no link, and resetting the password and signing out everywhere end them only when the person chooses that (addendum). Links are not ways to sign in. `/account/texts` shows them.
- Negative: a proxy in front of the app that asks for a password itself (Basic Auth) needs the header `Authorization` too, so `/edit` probably does not work behind it (README, "Reverse proxy").
- Negative: tools that are made from the OpenAPI document may leave the header out: OpenAPI ignores a parameter named `Authorization`.

## Open points

- **Whose limits a text without an owner counts for**, and how its author gets the first link: #54.
- **A web page to write a new text**: #58. Until then the API does that.

## Alternatives considered

- **A field `edit_mode`** next to the link: two facts that have to agree, and a mode "link" without a link.
- **Several links per text, with names**: useful to tell people apart, and it needs a list, limits and a page. One table more can add that later.
- **The secret in the path or in the query string**: in every log and in the history.
- **A session for a link** (a cookie after the first request): a second kind of session that has to be ended when the link ends, for one request saved.
- **A wait after wrong secrets**: see decision 6.
- **The owner confirms the password before making a link**: a stolen session can change the text anyway, and the owner sees the link. Invitations are made without it too.

## Links

- SPEC sections 6, 8.1 and 10; ADR 0005, ADR 0030, ADR 0045, ADR 0064, ADR 0067, ADR 0068; [hosting.md](../security/hosting.md), [auth.md](../security/auth.md).

## Addendum: ending all links with a reset or a sign-out (2026-12-26)

The owner decided that whoever resets the password or signs out everywhere is asked whether the edit links should end too.

1. **A choice, and off by default.** A link is given away on purpose, and somebody who signs out because of a lost phone should not take it from others unasked. Whoever fears that somebody else had the account ends all of them with one tick.
2. **Fields in the requests that there are**: `end_edit_links` in the body of `POST /api/v1/auth/password-reset`, and `?end_edit_links=true` for `DELETE /api/v1/auth/sessions`, next to `revoke_tokens`. Without them everything is as before.
3. **In the same transaction** as the new password or the end of the sessions: all of it happens or nothing. Each link that ends has its row `site.edit_link_removed` in the audit log, with the session as the actor, or the account after a reset. A change that is being
   published at that moment still appears (decision 7).
4. **The links of the person's own texts, and no others.** Service accounts are accounts of their own, which nobody signs in to and which have no password. An admin withdraws nothing there with a sign-out; whoever has a token of the service account does it for each text.
5. **How many ended is said only after a sign-out** (`ended_edit_links`). The answer to a reset stays an empty `204`, and the page does not say how many there are: whoever has only the link of a reset has not shown yet that the account is theirs.
   Whoever has only the mailbox can end all edit links with a reset, also when the account has a second factor; a reset already ends all sessions and API tokens in the same way.
6. **API tokens stay after a sign-out unless `revoke_tokens=true` is given too**, and one with `sites:write` can make a new link. The page says that they stay.
7. **No command**: the operator has none that resets a password or signs somebody out. `reset-link` only makes the link, and the choice belongs to whoever uses it. `site remove-edit-link <id>` ends a single one.
