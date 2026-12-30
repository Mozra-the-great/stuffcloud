# Web app: shell, texts, styles, API client

## `web/apps/web/src/app`

App shell, router, pages, tool registry + `ToolFrame`; mascot and sticker art URLs are read from kern's package.

- `kern-art.ts`, `mascots.ts`, `season-art.ts`, `stickers.ts`: the URLs of kern's art
- `pages/`: the pages of the shell
- `registry.ts`: tool registry
- `router/`, `routes.ts`: router
- `season.ts`, `season-layer.ts`: the season layer; the shell imports only `season.ts`, #199
- `shown-tools.svelte.ts`: the tools without the switched-off ones; ADR 0038
- `tool-switches.ts`: (lazy) asks the server which tools are switched off; ADR 0038
- `ToolFrame.svelte`: the frame of every tool

## Other folders of `web/apps/web/src`

- `assets/fonts`: self-hosted
- `assets/models`: the U²-Netp model of `image-background` with its Apache-2.0 text, ADR 0024; fetched by the worker at
  the first cut
- `gallery/`: component gallery
- `legal/`: what `/privacy` and `/imprint` say, ADR 0044; `facts.json` is compared with the server by a test
- `styles/fonts.css`: the font faces
- `styles/theme.css`: base styles; every token is kern's `--k-*`, an app-local `--sc-*` token exists only while it waits
  for a kern issue
- `sw/`: offline service worker `/sw.js`, ADR 0017; emitted by `scripts/service-worker.ts`

## `web/apps/web/src/i18n`

German and English, typed keys, checked in CI.

- `messages/{de,en}.ts`: shell catalogues: app chrome, shared strings and `tool.<id>.name|description|keywords`
- `pages/account.ts`: the texts of the account pages
- `pages/admin.ts`: of the admin area
- `pages/audit.ts`: of the audit log
- `pages/data.ts`: of the copy and the deletion of an account
- `pages/factor-needed.ts`: of a second factor that the server asks for (ADR 0077)
- `pages/factor-page.ts`: of the page of the second factor alone
- `pages/legal.ts`: of the privacy page and the imprint
- `pages/passkeys.ts`: of the passkey page
- `pages/provider.ts`: of the way back from a provider and of the linked account
- `pages/reports.ts`: the reports about sites in the admin area (#55)
- `pages/second-factor.ts`: of the second factor, for every page that confirms a session
- `pages/sessions.ts`: of the page of the own sessions
- `pages/texts.ts`: of the edit links of texts, and of the page of whoever has one
- `pages/tokens.ts`: of the own API tokens and of every page with a list
- `pages/upload.ts`: of the upload to an own site
- `pages/usage.ts`: of the storage of the own sites
- `pages/zones.ts`: of the zones
- `scope.ts`: `defineMessages`
- `shared/pdf.ts`: what the PDF tools share
- `tools/<id>.ts`: the tool's own texts, de + en, typed keys, loaded with the tool's lazy chunk

## `web/packages/api-client`

- `scripts/`: OpenAPI generation script
- `src/`: typed client
- `src/generated/`: the generated schema, committed; CI compares it
