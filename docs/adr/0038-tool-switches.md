# ADR 0038: Tools are switched off by a settings group that can only take tools away

- Status: Accepted
- Date: 2026-12-23
- Decided in: issue [#39](https://github.com/Mozra-the-great/stuffcloud/issues/39) (A-09), [SPEC 7](../SPEC.md#7-toolbox)
- Supersedes: in part decision 7 of [ADR 0012](0012-tool-registry-and-worker-pool.md): the admin toggle does not
  replace `tools.config.json`, both exist

## Context

An operator may not want every tool on the instance. Until now that needed a rebuild with another
`tools.config.json`. ADR 0012 announced a server setting in its place. The tools, however, are a static app that has
to work offline ([ADR 0017](0017-offline-service-worker.md)) and without the API, and the end-to-end tests fail a
tool page that sends anything but the reads they know (T-06). The registry of the tools lives in the web app;
the server does not depend on it.

## Decision

1. **The settings group `tools`** has one field, `disabled`: the ids of the tools that are switched off, each once,
   in the order they were written. Never written means none. `GET /api/v1/settings/tools` is public, because the app
   reads it before anyone logs in; `PUT` and `DELETE` need `admin:settings:write`, for a session or an API token, like
   `appearance`. No step-up: nothing it changes opens an account (ADR 0026). The bootstrap file takes it too.
2. **The server knows the ids** as a list in `core` (`TOOL_IDS`), which is the enum of `ToolId` in the OpenAPI document. A
   web test compares it with the directories in `src/tools`, so a tool that is added or renamed without it fails CI.
3. **An unknown id is refused on a write** (`422`, naming the entry), as ADR 0012 decided for the file: a typo must not
   leave a tool switched on. **On a read it is kept**: after an update that dropped a tool the stored list still reads, and
   the reader ignores what it does not know. The next write has to leave the id out.
4. **It can only take tools away.** What the app shows is the tools of the build, without those of
   `tools.config.json`, without those of the setting. The file stays: it is the choice of whoever builds the
   image, it holds from the first byte and offline, and no admin session can undo it.
5. **How the static app learns of it** (built with the page for the admin area, the next part of #39):
   - The app draws at once with the last answer it knows (`localStorage`), or with all tools of the build. It never waits.
   - After the first drawing it sends one `fetch` of `/api/v1/settings/tools`, without a query, as it does for the season.
     `404` means none is switched off. Any other failure, or being offline, keeps the last answer.
   - A new answer changes the navigation, the search and the routes. A tool that is open stays until the person leaves it, so
     nobody loses work. The route of a switched-off tool then shows the page for unknown addresses, as with the file.
   - The service worker does not touch it: it never answers for `/api`. The privacy check of the e2e tests gets
     exactly this path as a further exemption, for the page and never for the worker.
6. **It is not an access rule.** The code of a tool is static, runs in the browser and can be loaded by whoever reaches the
   app; somebody offline may keep a tool until the next answer. A tool never needs the server, so there is
   nothing the server could refuse.
7. **The host command is for all settings groups**: `stuffcloud-app settings get|put|delete <group>`, with the documents,
   checks and audit rows of the API, through the same functions. The document is read from stdin and never an argument,
   because that of `smtp` may hold a password. It also closes the gap that `signup` and `smtp`, which no API token may write
   (ADR 0026), could only be changed in a browser session. A test compares the groups with the OpenAPI document.

## Consequences

Positive
- An admin switches a tool off without a rebuild, by the API, on the host or in the bootstrap file.
- The tools work without the API as before; a broken or missing server cannot take one away.

Negative
- A new tool needs a line in `core` and the regenerated client. `pnpm new-tool` says so, and the test names the file.
- On the first visit a switched-off tool may be visible until the answer is there.
- A list that names a dropped tool cannot be written back unchanged; clients have to drop ids they do not know.

## Alternatives considered

- **Put the setting into the page** (the server renders the ids into `index.html`): no flash, but the page comes from the
  static files of Caddy and from the cache of the service worker, and would have to be dynamic for this alone.
- **Wait for the answer before drawing**: no flash either, but the first page would depend on the API.
- **Accept unknown ids with a warning**: friendlier across versions, but nobody reads a warning in an answer that says
  "updated", and the tool stays on.
- **Replace the file**, as ADR 0012 planned: an operator who builds an image without a tool would have to trust every admin.
