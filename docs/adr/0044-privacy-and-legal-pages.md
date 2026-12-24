# ADR 0044: The privacy page is part of the app, the operator's texts are a settings group

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#42](https://github.com/Mozra-the-great/stuffcloud/issues/42) (A-12), [SPEC 13](../SPEC.md#13-internationalisation-and-privacy)

## Context

Whoever runs an instance has to tell the visitors what is stored about them, who runs the server and where to
report misuse. What the software stores is the same everywhere and known only to its code; who runs it differs
everywhere and is known only to the operator. A text that is written once and never compared with the code is wrong
after a few releases.

## Decision

1. **Two public pages**, `/privacy` and `/imprint`, linked in the footer of every page, in German and English. They are lazy
   chunks among the pages of the shell, so the service worker has them after the first visit
   ([ADR 0017](0017-offline-service-worker.md)): they need no account and mostly no server.
2. **The privacy text belongs to the app** and describes the software. It says that it is a template and no legal advice, and
   names no law.
3. **The operator's texts are the settings group `legal`** (ADR 0010): `imprint`, `abuse_email`, `privacy_additions_en`,
   `privacy_additions_de`. Every field is there and may be empty; never written means all empty. `GET` is public, `PUT` and
   `DELETE` need `admin:settings:write`, without a step-up, like the other groups that open no account
   ([ADR 0026](0026-step-up-for-mail-and-sign-up-settings.md)). The host command and the bootstrap file take it.
4. **They are plain text.** No markup, no Markdown, no links: the page puts them in as text and keeps the line breaks. The
   server refuses white space at the edges, control characters other than the line feed, and characters that are invisible or turn the
   direction of the text; at most 4000 characters for the imprint and 10,000 per language for the additions. The address
   is one valid e-mail address, and the link is made from it alone.
5. **What is empty is missing, for the admin.** `/admin/legal` lists it. Visitors never see a placeholder: the part is left out,
   and an imprint without anything says in one sentence that the operator has published nothing. Additions in only one language
   are shown to everybody, marked with their language.
6. **The periods are those of the server.** `GET /features` names what the deployment configuration can change (`retention`:
   audit log, idle and longest time of a session). Without an answer the page shows the defaults and says that they are the
   defaults. No answer is kept in the browser, so an old imprint is never shown as the current one.
7. **Tests compare the text with the code.** Names and numbers stand in one file, `web/apps/web/src/legal/facts.json`:
   - an integration test compares it with the constants of the server, and the list of the database tables with the one the text was
     written for;
   - a unit test looks for everything in the sources that sets a cookie or stores something in the browser;
   - every end-to-end test compares what the pages have really left in the browser with the list.

   A new cookie, key, table or period fails one of them until somebody has read the text again.

## Consequences

Positive
- An operator gets a privacy page that fits the version they run, and has to write only what the software cannot know.
- No text of an admin can run anything or lead anywhere.

Negative
- The sentences themselves are not checked, only the names and numbers in them.
- Whoever changes what is stored has to write in two languages.
- An operator who wants another privacy text cannot replace it, only add to it. They can link their own page from the reverse
  proxy or change the source.
- The imprint cannot have a link.

## Open points

- Deleting an account and a copy of its data ([ADR 0045](0045-export-and-deletion-of-an-account.md)) have an API and a host command, but no
  page in the web app; until it is there the privacy page says to ask the operator.

## Alternatives considered

- **Let the operator write the whole text**: then nobody compares it with the code, and an empty one is the usual one.
- **Markdown or a small set of HTML**: a parser and a sanitiser for a text that needs neither, and links an attacker with an admin
  session could use for phishing.
- **Pages made by the server**: readable without scripts, but a second way to render pages with its own styles, languages and
  header sets; the tools need scripts anyway.
- **Keep the last imprint in `localStorage`**, as the tool switches do: one more entry to explain, and a withdrawn imprint would live on.

## Links

- Checklist for operators: [PRIVACY-AND-LEGAL.md](../PRIVACY-AND-LEGAL.md); every table: [ACCOUNT-DATA.md](../ACCOUNT-DATA.md)
- [ADR 0010](0010-api-first-and-configuration-as-code.md), [ADR 0028](0028-session-in-the-browser.md), [ADR 0035](0035-audit-log.md), [ADR 0038](0038-tool-switches.md)
