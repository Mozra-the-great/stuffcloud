# ADR 0030: Secrets of links in the browser, and what the password pages ask and say

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#141](https://github.com/Mozra-the-great/stuffcloud/issues/141) (account web UI, part 2),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication)
- Supersedes: nothing. It continues [ADR 0028](0028-session-in-the-browser.md); its `rotated()` is `renew()` now, which takes
  the whole answer and says how many recovery codes are left.

## Context

Invitation and reset links carry their secret in the fragment (`/register#invitation=...`,
`/password-reset#token=...`, [ADR 0005](0005-auth-model.md)). A browser does not send a fragment, but it keeps it in the
address bar and the history, and every script of the page can read it. Whoever has the secret of a reset link has the
account. A password change needs a session that confirmed its password in the last five minutes
([ADR 0020](0020-second-factor-and-step-up.md)). And what an instance offers (registration, mail) is a setting.

## Decision

1. **The page takes the secret out of the address before it draws anything** (`takeSecret` in `src/account/fragment.ts`,
   `history.replaceState`), also a damaged one. From then on it is in the memory of the page only: not in the address, the
   history, a storage, the document or a message. A reload loses it; the link still works until it is used. It is not
   validated by a request of its own: it goes into the body of the one `POST` that uses it. A link opened in a tab that
   shows the page already changes the fragment only, so the pages listen to `hashchange`.
2. **What the browser keeps by itself is accepted.** The list of performance entries and the service worker's navigation
   event can have the full address of the load. Only scripts of the own origin read them, the content security policy
   allows no others, and the worker neither stores nor logs an address: it caches the shell under `/` (ADR 0017).
   The end-to-end test reads the caches, the storages and the server's log.
3. **What is offered comes from the API**, never from the build: `GET /api/v1/settings/signup` (a `404` is the default,
   `invite-only`) and `GET /api/v1/features`. The login page links to the registration only in mode `open`; with
   `invite-only` the invitation link is the way in, and `/register` says so. "Forgot your password?" is always there,
   because its page also says what to do where no mail is sent. Without an answer the login page shows no registration link,
   and the two pages show the error page with "Try again".
4. **No page says whether an account exists**, with one exception that the API makes: a registration names a login name or
   an address that is taken (field error `taken`), because nobody could choose another one otherwise; it is throttled.
   The answer to a reset request is the same text for every name, does not repeat the name and says which accounts get no link.
5. **The password page confirms the session with the password it was given.** It sends the change; on `step-up-required`
   it sends `POST /api/v1/auth/step-up` with the current password and then the change again. The visitor types the password once,
   and only an account with a second factor is asked for a code. The API does not say which kinds of codes the account
   has, so both are offered.
6. **The page says what ends**, before and after: a reset ends every session and every API token of the account, a change ends
   the other sessions and leaves the API tokens. When no answer comes, it says that the outcome is not known.
7. **The rules of a password stay on the server.** The client checks for an empty field and for two different entries only. A
   refusal lists the possible reasons in the language of the page; the server's `detail` is English and is not shown.

## Consequences

- An invitation or reset page that is reloaded needs the link again.
- The minimum length is configurable and the API does not publish it, so the hint names the default and says that it can differ.
- A new kind of link uses `takeSecret` and gets a case in `e2e/specs/account-links.spec.ts`. The edit link of a text is used more than once, so its secret goes into a
  header and not into a body ([ADR 0069](0069-edit-links-of-texts.md), decision 3).

## Alternatives considered

- **Leave the fragment until the form is sent:** a reload keeps working, but the secret stays in the history of a shared computer,
  in a copied address and in a synchronised browser history when the visitor gives up.
- **Keep it in `sessionStorage`:** survives a reload, and is one more place every script and extension reads.
- **Check the secret when the page opens:** an endpoint more that answers guesses, and a link preview could trigger it.
- **A page of its own for the step-up:** the visitor would type the same password twice in a row.

## Links

- [ADR 0010](0010-api-first.md), [ADR 0015](0015-optional-mailer.md), `web/apps/web/e2e/README.md`
