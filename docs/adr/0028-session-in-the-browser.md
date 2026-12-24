# ADR 0028: The session in the browser: read on the account pages only, one store, late answers dropped

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#141](https://github.com/Mozra-the-great/stuffcloud/issues/141) (account web UI, part 1),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [SPEC 14](../SPEC.md#14-quality-ci-and-testing)
- Supersedes: nothing. It is the web side of [ADR 0005](0005-auth-model.md) and
  [ADR 0020](0020-second-factor-and-step-up.md), and adds an exemption to the privacy check that
  [ADR 0017](0017-offline-service-worker.md) extended before.

## Context

The API has sessions, the second login step and a CSRF token that changes at every login and rotation.
The web app had tools only: they work without a server, and the end-to-end suite fails when a page sends
anything but `GET`s of its own assets. The account pages are the first that talk to the API and write.
Four questions shape every later account page: when the browser asks who is signed in, how the state
stays right when answers overtake each other, where the visitor goes after the login, and how the
privacy check lets these pages through without opening a hole for the tools.

## Decision

1. **Only the account pages ask for the session.** `GET /api/v1/auth/session` is sent when `/login` or
   `/account` opens, and before a login that has no CSRF token yet. The home page, the tool list and the
   tools never send it: a visitor who never signs in is not asked about, a tool page tells the server
   nothing about who uses it, and an absent or unreachable API changes nothing there. The price: the header
   cannot say who is signed in. Its entry is the same link "Account" for everybody and leads to `/account`,
   which sends a visitor without a session on to `/login?next=%2Faccount`.
2. **One store for the page load** (`src/account/session.ts`, a plain class on the generated API client). It
   holds the view of the session and the CSRF token in memory only. Passwords, codes, the login challenge and
   the token are never in an address, a storage, a log or a message.
3. **Late answers are dropped.** Every `GET /auth/session` has a number. A login, a rotation and a sign-out mark all questions
   sent so far as out of date, and a taken answer marks its own number and those before it. An answer that
   arrives with a marked number is thrown away. So an old `authenticated: false` or an old CSRF token never replaces the
   newer state. A page that gets new tokens from another operation (step-up, password change) hands the
   token to `rotated()`.
4. **A `401` on a sign-out is checked, not believed.** It can mean "no session" or "this session was just
   rotated in another tab". The store asks `GET /auth/session` and repeats the sign-out with the new
   token while the answer still says `authenticated: true`, at most five times in all; then it reports a
   failure and never a success it did not see. If "everywhere" finds that this browser has no session any more, the
   page says that the other sessions were **not** ended.
5. **The target after the login stays inside the app.** `next` is resolved like the router does it and kept
   only when it is a path on the own origin (not `//host`, `/\host`, `/..//host`, no scheme) and not the login
   page itself; otherwise the target is `/account`. The app itself only writes account pages into it.
6. **The client decides no permission.** It shows what the server answers; there is no role check in it.
7. **The privacy check gets one narrow exemption.** A request is let through only when all of this holds: the
   test uses the mocked API (fixture `api`), the request is a `fetch` of the page (not of the service worker),
   the address of the page at that moment is on the closed list `ACCOUNT_PAGES`, and the target is the own
   origin below `/api/v1/` without a query string. A watched file is searched for in these requests too. Tool
   pages keep the strict rule, and a test-only tool that calls the API proves it. A unit test also forbids the
   API client and `src/account` in the source of a tool.
8. **The account pages are not in the offline cache.** Their code is in `src/account`, outside the
   precached shell, and `/api/` is never answered from or put into a cache (ADR 0017). Without a network they show
   the error page.

## Consequences

- The shell grows by the header entry, two routes and the check of `next` only; the API client loads with the
  account pages (numbers: [PERFORMANCE.md](../PERFORMANCE.md)).
- A new account page needs a route, a scope of texts in `src/i18n/pages/` and an entry in `ACCOUNT_PAGES`.
- The header cannot show a name or a "sign out" on tool pages. If that is wanted later, it needs a new decision
  about what a tool page may ask.
- Two tabs do not tell each other about a login or a sign-out; the next request of the other tab finds out. The API
  client repeats a write once after a rejected CSRF token.

## Alternatives considered

- **Read the session at every start of the app** and show the name in the header: a request to the server for every
  visitor of every tool, a bigger shell, and a header that changes after the first paint.
- **Read it at every start, but only with a hint** (a readable cookie or a storage entry "was signed in"): it leaves a
  trace of the account in the browser and still sends the request from tool pages.
- **Abort the older request instead of a counter:** an answer that has already arrived cannot be aborted, and
  every caller would have to carry the signal.
- **A separate Playwright project without the privacy check for account pages:** then nothing would watch what these
  pages send elsewhere.

## Links

- [ADR 0010](0010-api-first.md), [ADR 0011](0011-spa-routing-and-i18n.md), `web/apps/web/e2e/README.md`

## Addendum: the admin area (2026-12-23, #39)

The admin area (`/admin` and one address per page below it, code in `src/admin`) follows this decision, with two gaps
filled:

- **Decision 6, what the role is used for.** The account page shows the link to the admin area only to an admin, and
  the area explains itself to everybody else instead of showing forms that cannot work. That is presentation, taken
  from `GET /account`. No request is held back or allowed by it: the server decides about each one, and a `403` that
  comes while a page is open leads to the same explanation.
- **Decision 7, one query string.** A write of a settings group, `POST /admin/secrets/rewrap` and the revocation or
  rotation of one API token (`/admin/users/{login}/tokens/{name}`) may carry exactly `?dry_run=true` (SPEC 10.2) when it comes from an admin page. Every other query stays a violation, there too.

## Addendum: lists that are searched (2026-12-23, #39)

Decision 7 left no query but a dry run. The admin area has two lists that the server searches, and one more kind of dry run:

- `GET /admin/users` may carry `search`, `role`, `state` and `after` from `/admin/users`, and `GET /admin/audit` may carry `actor`,
  `action`, `kind`, `key`, `category`, `from`, `until` and `after` from `/admin/audit`; each once, with a value of the right form.
- `?dry_run=true` is also possible from `/account/tokens` for a write of the own API tokens (`/api/v1/tokens`, one of them, its rotation; #418), and
  from there for nothing else.
- `?dry_run=true` is also possible from `/account/data` for `DELETE /api/v1/account` (#41), and from there for nothing else.
- `?dry_run=true` is also possible for a change or the deletion of one account or service account, of one API token, and for revoking all tokens of an account.

What an admin types into such a search is about accounts and the log of the instance, never a file; the content rule holds there too.

## Addendum: the way back from a provider (2026-12-24, #36)

A login through a provider (ADR 0043) leaves the app and comes back with a page load, which decisions 2, 5 and 7 did not think of:

- **One entry in the storage of the tab.** `stuffcloud.provider-next` in `sessionStorage` is the path to go on to after the login, and
  nothing else: no `state`, code, ticket or name. The page `/login/oidc` takes and removes it before anything else, and checks it like
  `next` in an address. Without a storage the target is `/account`.
- **The answer leaves the address first.** `/login/oidc` reads `state`, `code`, `iss` and `error`, takes them out of the address
  and the history entry with `replaceState`, and only then sends them. They and the ticket for the choice of a name are in memory only. The
  text of an error is never shown: somebody else wrote it.
- **`next` never leads to `/login/oidc`**, like it never leads to the login page.
- **The privacy check knows that address.** A page load of `/login/oidc` may carry exactly those four parameters, each once and of the form the mock
  uses. The provider writes that address, never a page.

## Addendum: another account in another tab (2026-12-24, #453)

"The next request of the other tab finds out" was not enough: when somebody else had signed in in another tab, the repeated write went to
their account. What is confirmed on a page is meant for the account the page shows. So:

- **The store knows for each CSRF token whose it was.** When a write is refused for its token, the store asks who is signed in. The same
  account: the write is repeated with the new token, as before. Another one: it is not, and the store keeps the old account and
  token, because the page still shows them; its next write is refused in the same way.
- **The page hears that its session has ended**, which is true for its account, and does what it does then: it asks anew, some by way of the
  sign-in page, which leads back at once. The question that finds another account says so in a message with both names.
- **A sign-out does not end the session of somebody else.**
- **What is about no account goes with any session**: signing in (through a provider too), registering, a reset link (`writeAsAnybody`).
- *Telling the tabs about each other* (a `BroadcastChannel`) would be faster, not safer: a message can come late or never. Not done.

One gap stays: an account that was deleted and made again with the same login name looks the same to the store. For the deletion the
`ETag` tells them apart ([ADR 0045](0045-export-and-deletion-of-an-account.md)).

## Addendum: why the visitor went to the provider (2026-12-24, #36)

The way back from a provider finishes a link and a confirmation too, so the one entry in the storage of the tab is `stuffcloud.provider-trip`
now (before: `stuffcloud.provider-next`) and says why the visitor left (`sign-in`, `link` or `step-up`) next to the path to go on to.
Still nothing else: no `state`, code, ticket or name.

The page load on the way back is a new one: the store does not know whose page began it, so it cannot tell another account from the same
one. The server does: an open link or confirmation belongs to one session of one account ([ADR 0043](0043-oidc-login.md)), and is
refused for whoever has signed in meanwhile.

## Addendum: a way back that this tab did not begin (2026-12-24, #479)

The page `/login/oidc` sends the answer in its address by itself only when `stuffcloud.provider-trip` was there; otherwise only after a click.
What stays there after the return is the word `over`, no longer nothing. Why: [ADR 0054](0054-links-and-lost-logins.md), decision 5.

## Addendum: a trip that was given up, and one that was cut off (2026-12-24, #493)

- The shell turns `stuffcloud.provider-trip` into `over` as soon as the tab shows any page of the app but `/login/oidc`: on a page load, a change of the
  address, and a page out of the back/forward cache. So a tool page touches this one entry too, but asks the server nothing (decision 1 stays).
- While the answer for a link or a confirmation is on its way to the server, the entry is `over`, the purpose and the path to go back to. It is for a page
  that is loaded again meanwhile and never starts a request.

Why: [ADR 0054](0054-links-and-lost-logins.md), addendum.
