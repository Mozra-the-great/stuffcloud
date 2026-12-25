# Structure of the repository

What is where. Read this page first, then the file of the area you work in: it says what each module is for and
which rules hold for it. The specification is `docs/SPEC.md`, decisions are in `docs/adr/`.

## Files of this folder

- [app.md](app.md): `crates/app`, the LAN API and the command line
- [core.md](core.md): `crates/core`, domain types and rules
- [db.md](db.md): `crates/db`, the SQLite database
- [docs.md](docs.md): `docs/` and `changelog.d/`
- [ops.md](ops.md): containers, compose files, CI, CI helpers, fuzzing, the files in the root
- [small-crates.md](small-crates.md): `crates/edge`, `crates/edge-db`, `crates/mail`, `crates/oidc`, `crates/passkey`,
  `crates/storage`, `crates/text`
- [web-account.md](web-account.md): the account pages and the admin area of the web app
- [web-app.md](web-app.md): the shell of the web app, its texts, styles and assets, the API client
- [web-checks.md](web-checks.md): tests, browser tests, budgets, measurements and scripts of `web/`
- [web-tools.md](web-tools.md): the tools and what they share, `packages/tools`

## Crates

- `crates/app`: LAN API (axum) and CLI, the binary `stuffcloud-app` ([app.md](app.md))
- `crates/core`: domain types and validation, no I/O ([core.md](core.md))
- `crates/db`: SQLite: migrations, resource store, accounts, sessions, zones, sites ([db.md](db.md))
- `crates/edge`: the only process that the internet can reach ([small-crates.md](small-crates.md))
- `crates/edge-db`: the file that `app` writes for `edge` ([small-crates.md](small-crates.md))
- `crates/mail`: the delivery side of the optional mailer ([small-crates.md](small-crates.md))
- `crates/oidc`: check of what an OpenID provider answers ([small-crates.md](small-crates.md))
- `crates/passkey`: check of WebAuthn answers ([small-crates.md](small-crates.md))
- `crates/storage`: files of hosted sites ([small-crates.md](small-crates.md))
- `crates/text`: the page of a hosted text ([small-crates.md](small-crates.md))

## Web

`web/` is a pnpm workspace (Node 24, own lockfile); the backend never depends on it.

- `web/apps/web`: Svelte + Vite SPA (static build); its folders are below
- `web/packages/api-client`: typed client of the API ([web-app.md](web-app.md))
- `web/packages/tools`: manifest schema, `defineTool`, worker pool ([web-tools.md](web-tools.md))
- `web/tests`: tests of the workspace configuration ([web-checks.md](web-checks.md))

Folders of `web/apps/web/src`:

- `src/account`: login, registration, the pages of the own account ([web-account.md](web-account.md))
- `src/admin`: the admin area ([web-account.md](web-account.md))
- `src/app`: app shell, router, pages, tool registry ([web-app.md](web-app.md))
- `src/assets`: self-hosted fonts and models ([web-app.md](web-app.md))
- `src/gallery`: component gallery ([web-app.md](web-app.md))
- `src/i18n`: the texts, German and English ([web-app.md](web-app.md))
- `src/images`: what the image tools share ([web-tools.md](web-tools.md))
- `src/legal`: what the privacy page and the imprint say ([web-app.md](web-app.md))
- `src/pdf`: what the PDF tools share ([web-tools.md](web-tools.md))
- `src/styles`: fonts and base styles ([web-app.md](web-app.md))
- `src/sw`: offline service worker ([web-app.md](web-app.md))
- `src/tools`: one directory per tool ([web-tools.md](web-tools.md))
- `src/wasm`: loading of WebAssembly files ([web-tools.md](web-tools.md))

The other folders of `web/apps/web` (`bench`, `e2e`, `perf`, `scripts`, `tests`) are in [web-checks.md](web-checks.md).

## Everything else

- `.cargo/`, `.github/`, `docker/`, `fuzz/`, `scripts/ci/`, `tests/serving/`, the compose files and the configuration
  files in the root: [ops.md](ops.md)
- `.claude/`: `agents/` holds the roles of the CI review ([ops.md](ops.md))
- `changelog.d/`, `docs/`: [docs.md](docs.md)

## Keeping it up to date

- A pull request that adds, moves, renames or removes a module or folder, or changes what it is for, changes its entry
  here in the same pull request.
- One entry per file or topic, on lines of its own: a bullet with the name, a colon and what it is for, wrapped at 120
  characters. Put it at its alphabetical place in its group. Never append to the entry of another module: two pull
  requests that touch the same line always conflict.
- Every module of a crate has an entry. In `web/` a folder has one, and a file that others need to know. `*_tests.rs`
  next to a module needs none.
- Say what the module is for and which rule holds for it, and name the ADR or issue. How it works belongs in the module.
- A new crate or a new folder of `web/apps/web/src` also gets its line on this page, a new file in this folder its link.
  `scripts/ci/test_structure_docs.py` checks both.
