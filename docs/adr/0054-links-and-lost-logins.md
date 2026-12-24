# ADR 0054: A link names the account, and a login that nobody here began is asked about

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#479](https://github.com/Mozra-the-great/stuffcloud/issues/479), part of
  [#43](https://github.com/Mozra-the-great/stuffcloud/issues/43)
- Supersedes one part of [ADR 0043](0043-oidc-login.md): decision 12 asked for a fresh step-up here and nothing at the provider when an
  account is linked. The rest of it stays.
- Completes the addenda of [ADR 0028](0028-session-in-the-browser.md) about the way back from a provider

## Context

The check of the web pages of the single sign-on found that a link takes whatever session is open at the provider. On a shared computer that is
somebody else's, and nobody was told: the owner believed their own account was linked, and the other person could log in to theirs from
then on. The other findings are about what an admin and a visitor are not told before something happens.

## Decision

1. **A link asks for a new login at the provider, exactly like a step-up** (`prompt=login`, `max_age=60`), and is refused when `auth_time` is
   older than that. A login still takes the session there: nothing is given to anybody by it.
2. **The answer to a link names the account at the provider once** (`account_name`): `preferred_username`, or else an address the provider has
   checked. It is the text of a stranger, so it has at most 64 characters, and control, invisible and direction characters are replaced; the page
   isolates its direction too. It is not stored, not logged and in no list. The page says how to undo the link.
3. **A provider that sends no `auth_time` gets an answer of its own**, `409 provider-without-login-time`, for a link and a step-up. It is no guess of
   anybody: it does not count as a failed attempt and is no row in the audit log, and the reason `no_auth_time` is an error in the server log.
   Such a provider still logs people in.
4. **A write of the group `oidc` that changes or removes the issuer says whom it costs the login** (`lost_logins`): how many accounts are linked
   with the old issuer and not with the new one, and how many of them have neither a password nor a passkey. A dry run says it beforehand, and
   the page asks for it before the question of a reset. It is counted in the transaction of the write, so API, command line and page have the same
   numbers. It is absent when nobody is concerned. Nothing is refused: the operator may have reasons, and a reset link helps.
5. **The page `/login/oidc` sends an answer by itself only when this tab began the trip.** Otherwise it says that no sign-in was started here and
   sends it after a click. Whoever sends somebody such an address can no longer use up attempts of their address, or
   have their browser finish anything, by the page load alone. After the return a mark (`over`) stays in the storage of the tab in place of the
   trip. It tells a page that was loaded again, which then looks whether there is a session, from one that was opened by a link, which asks the
   server nothing.

## Consequences

Positive
- The wrong account at the provider is noticed when it is linked, and usually before.
- The admin knows the number before the change, not from the people who cannot get in.

Negative
- Linking takes one password more, and does not work with a provider without `auth_time`. OpenID Connect demands the claim when `max_age` is asked for.
- Whoever has no storage in the tab (some private windows) clicks once more at every login through the provider, and cannot link or confirm there
  (addendum).
- A passkey counts as another way in although one of a former address of the app does not work. The database does not know the address, and the
  number is a warning, not a rule.

## Open points

None.

## Alternatives considered

- **Show the name before linking and ask**: the account would have to wait in memory between two requests, like the choice of a login name. With a
  new login the person has just typed that name; the answer afterwards is enough, and unlinking is one click.
- **Store the name and show it in the list of links**: more about a person than is needed, and it gets old. Rejected.
- **`prompt=select_account`**: optional in the protocol, and proves nothing afterwards. Rejected.
- **Refuse a new issuer while accounts would be locked out**: a provider that is gone could not be replaced. Rejected.
- **Drop an answer that this tab did not ask for**: browsers without a storage could not log in at all. Rejected.

## Addendum: what the check after the merge found (2026-12-24, #493)

No decision changes; in these places the text above said more than the code did, or left a case out.

- **An invisible character is what Unicode calls one** (completes 2): a control character, a line separator, a format character
  (`General_Category=Cf`), a default ignorable code point, and the empty Braille pattern U+2800. The table and its source are in
  `crates/core/src/hidden_char.rs`. A name with nothing else in it is no name, so the checked address is shown instead. Texts that their owner
  or an admin types (names of passkeys, the name of the button, the sender of mails and its login, groups, the texts of the operator) follow
  the same table, but may have what ordinary writing has: soft hyphens, variation selectors (many emoji have one) and drawn signs of a few
  scripts. What was stored under the older rule is still read and shown; it has to be corrected when it is written again.
- **A provider may name nobody** (completes 2). Then the page says so, and to unlink and link again when in doubt.
- **The message with the name goes with the session** (completes 2): when the page hears that the account is no longer signed in, the message
  is closed, so the next person at the screen does not read it.
- **The page asks before another issuer is saved, too** (completes 4). It does the dry run first and shows the number in a question. When the
  dry run fails or somebody else changed the settings meanwhile, it says so and writes nothing. The API and the command line have the dry run
  for that, and ask nothing.
- **A trip ends as soon as the tab shows another page of the app** (completes 5), also one out of the back/forward cache. Before, somebody who came
  back with "back" had a trip that waited for the next address of `/login/oidc`, whoever wrote it. One gap stays: whoever follows
  such an address while still at the provider, before any page of the app is shown, has a trip that is open. The server then refuses the answer, and
  it counts as one failed attempt.
- **A link or a confirmation on its way leaves a note** (completes 5): the mark is `over link <page>` or `over step-up <page>` until the
  server has answered. A page that is loaded again in that time says what is not certain, sends nothing, and leads back.
- **A tab without a storage can log in, but can neither link an account nor confirm a session through the provider** (corrects "clicks once more"
  above, which is true for the login only). The way back would be taken for a login that nobody began, and the click would count
  as a failed attempt. So the page does not leave for the provider then and says why; the question on `/login/oidc` says that neither
  can be finished there. Passing the purpose through the address instead was rejected: a stranger could write it.
- **The page of the links is reachable while single sign-on is off**: the advice after a change that somebody does not know links to it. The menu of the
  account shows it only while there is a provider. A link that somebody else made works again when the same issuer is
  switched on, and the page says so next to it.

## Links

- `crates/oidc/src/token.rs`, `crates/app/src/oidc_api.rs`, `crates/db/src/identities.rs` (`lost_logins`), `web/apps/web/src/account/provider/`
- For operators: [docs/OIDC.md](../OIDC.md)
