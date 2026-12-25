# ADR 0049: How Caddy learns which sites exist

- Status: Partly superseded by [ADR 0050](0050-routes-follow-the-database.md) (decision 6, the order of the steps) and
  [ADR 0051](0051-tls-to-the-tunnel-listener.md) (decision 8, plain HTTP from the connector)
- Date: 2026-12-24
- Decided in: issue [#47](https://github.com/Mozra-the-great/stuffcloud/issues/47) (H-03). Fills in how the two listeners of
  [ADR 0009](0009-zone-model-and-shared-domain-isolation.md) and the headers of [hosting.md](../security/hosting.md) are built, on the file
  layout of [ADR 0048](https://github.com/Mozra-the-great/stuffcloud/pull/440); decides the open point "transport" of ADR 0009.

## Context

Caddy serves every site alone, from disk. Which sites there are, who may see them and which rules they have is in the database,
which only `app` reads. A switch to internal has to count from the next request on, and a failure on the way must never leave a site
public. Sites have to stay up while `app` is down or being updated, also when Caddy restarts meanwhile. The internet must not be
able to tell an internal site from a name that does not exist, not by the time an answer takes either.

## Decision

1. **The configuration of Caddy does not depend on the sites.** Its rules (headers, content types, listeners, routes of `edge`) are one
   file, `docker/caddy/serving.caddy`, generated from tables in `stuffcloud-core` (`stuffcloud-app caddyfile`) and committed. A deployment
   imports its snippets and brings addresses, directories and certificates. No list of sites is in it and creating one reloads
   nothing.
2. **One empty file per site switches it on:** `<routes>/<site base>/<name>.<kind>`. Caddy looks for it at every request. The kind is
   `internal` or `public`, then `anonymous` or `account`, then `-protected` when `edge` decides about each request (a password, burn after
   reading). No file means an unknown name. `public-anonymous` does not exist, and no rule would serve it.
3. **A change is one rename or one deletion,** so there is no moment with half of it. Files left behind cannot open a site: the
   tunnel listener serves nothing while a file of an internal kind is there as well, and the LAN listener takes the stricter one.
4. **`<routes>/<site base>/.no-interstitial` switches the warning page of a zone off.** Losing the file shows a page too many.
5. **Only `app` writes the routes; Caddy mounts them read-only, as it does the sites.** They are a copy: the database decides, and
   `app` makes them anew from it. They are not part of a backup.
6. **The order of the steps is the safe one.** On: the files of the site, then the database, then the route. Off, to internal, or to
   protected: the route first, then the database. When the route cannot be changed, it is deleted; when that fails too, the
   request fails and says so, and `app` tries again until it is done.
7. **The listener is the address of a snippet, not a value in a request.** `edge` has one port per listener. Forwarding and tunnel headers of the client
   are removed on both; `edge` gets the address of the client in `X-Forwarded-For`, one address, which Caddy takes from the
   tunnel connector only if the operator named that one as trusted.
8. **The connector talks plain HTTP to the tunnel listener,** over an internal network that only the two share. It runs on the same host, so TLS
   there would protect nothing and need a certificate that somebody has to renew. So `edge` must not derive the scheme of a site
   from the request: it is always `https`, or what the configuration says (dev stack).

What `edge` can rely on ([#104](https://github.com/Mozra-the-great/stuffcloud/issues/104)):

| Request | When |
|---|---|
| `GET /authorize` | Before every request to a protected site, with its `Host` and cookies, `X-Forwarded-Method` and `X-Forwarded-Uri`. `2xx` lets it pass, anything else is the answer. |
| `GET`, `POST` `/.stuffcloud/report`; `POST` `/.stuffcloud/unlock`, `/.stuffcloud/view` | From a visitor of a site this listener serves, at most 64 KB. Nothing else reaches `edge`, `/authorize` least of all. |

While `edge` is down these answer `502`, and nobody passes.

## Consequences

- Positive: visibility, class and protection take effect with the next request; nothing to reload, no connection dropped, no endpoint on Caddy
  that could change its configuration.
- Positive: with `app` stopped, every site is served as it was, also after a restart of Caddy.
- Positive: on the tunnel listener an internal site and an unknown name are the same lookups with the same result.
- Negative: with `app` stopped nothing changes either: an expired site stays until `app` is back.
- Negative: each request costs a few lookups of files, at most six for the route.
- Negative: the routes are a second place that has to agree with the database. `app` has to compare them at its start and from time to
  time, and to report when it cannot write.
- Negative: whoever can write the routes can publish a site. It is the same rule as for the files: only `app`.
- A name in upper case or with a dot at the end is unknown. Browsers send neither upper case nor, from a normal link, the dot.

## Open points

- **Certificates.** Caddy needs to know the site bases for the wildcard certificates, and those change with the zones (rarely). How
  that list reaches Caddy is decided with the certificates in the second part of #47; routing does not depend on it.
- When `app` compares routes and database, and what it reports: decided in [ADR 0050](0050-routes-follow-the-database.md).

## Alternatives considered

- **Loading the configuration through Caddy's admin API:** a route per site, loaded by `app` at each change. Works without files, but the endpoint
  controls all of Caddy and `app` would need it; a load that fails leaves the old state, so a site stays public; and after a restart
  Caddy depends on `app` or on a saved copy.
- **A generated configuration file and `caddy reload`:** the same, and a reload for each new site.
- **Asking `app` or `edge` at every request** (`forward_auth` for all): every site is down when that service is, and the internet-facing process
  would see all traffic.
- **The kind inside the file or as a link to the site:** Caddy cannot decide by the content of a file, and links are what HT-07 rules out.
- **A directory per listener with one file each:** a public site then has two files, and a switch is two steps.
- **A plugin for Caddy that reads the database:** our own Caddy build to maintain, and SQLite opened by the process that faces the internet.
- **TLS between connector and listener:** see decision 8; worth it only if the two ever run on different hosts.

## Links

- `docker/caddy/serving.caddy`, `crates/core/src/caddy.rs`, `crates/core/src/headers.rs`
- [SPEC 4](../SPEC.md#4-architecture-overview), [5.4](../SPEC.md#54-listeners-split-horizon-dns-and-the-tunnel), [8.5](../SPEC.md#85-sandbox-and-isolation-static-only);
  [threat model](../security/hosting.md); ADR [0006](0006-edge-and-core.md), [0009](0009-zone-model-and-shared-domain-isolation.md),
  [0017](0017-offline-service-worker.md), [0032](0032-account-sites-load-anywhere-send-home.md)
- Users: [#49](https://github.com/Mozra-the-great/stuffcloud/issues/49), [#53](https://github.com/Mozra-the-great/stuffcloud/issues/53), [#60](https://github.com/Mozra-the-great/stuffcloud/issues/60), [#104](https://github.com/Mozra-the-great/stuffcloud/issues/104)

## Addendum: the steps of a publish (2026-12-24, #472)

Decision 6 says "the files of the site, then the database, then the route" and leaves out what has to come before the files. The store
([ADR 0048](0048-filesystem-storage.md)) needs the intention in the database first: whoever looks for leftovers deletes what the database does not
know, and after a crash only a row says which site a draft was meant for. A publish is therefore:

1. The intention, in the database: the site, and the id of its draft, before the draft is made.
2. The files: into the draft, then the publish in the store.
3. The state "published", in the database.
4. The route. When and how it follows the database is the subject of [ADR 0050](0050-routes-follow-the-database.md).

After a crash the draft tells whether step 2 has happened: while it exists, it has not. A new site has no route before step 4, so nobody is served
files the database does not call published. A site that is replaced keeps its route and serves the new version from step 2 on.

## Addendum: a missing draft says nothing alone (2026-12-24, #476)

"While the draft exists, step 2 has not happened" cannot be turned round. After a crash between step 1 and the making of the draft there is no
draft either, and nothing was published. So the database has two states before "published":

- **"draft"**, from step 1 on: the id is chosen, the files are arriving. A missing draft means that it was never made; it is made again
  under the same id.
- **"publishing"**, written right before the publish in the store. Only now does a missing draft mean that the publish has happened, and steps
  3 and 4 follow. If the draft is there, it has not, and the publish is done again, or the state goes back to "draft".

A version that is to replace a site has these states of its own; the site stays "published" meanwhile.

## Addendum: who may leave the state "publishing", and when (2026-12-24, #486)

The states of the addendum before stay. Two of its rules were incomplete: that a missing draft in "publishing" means that the publish has
happened, and that a draft that is there means that it has not. Both hold only when no publish is running, and the first one only after
the disk knows it.

- **A publish outlives its request.** The store works on a blocking thread and goes on when the request is dropped. A second request would still
  see the draft and set the state back to "draft", and then the first one publishes. So "publishing", the publish in the store and the
  change of state after it run in one task of their own, which no request can end; a request only waits for its result.
- **Nobody else changes the state while that task runs**, and nobody discards the draft in "publishing" before the result is known. At
  the start of the process no such task runs, so what is found in "publishing" then is taken over by a new one.
- **After an error and after a restart the task repeats the publish** instead of looking for the draft. `DraftNotFound` then means "done", and the
  store answers that only after it has written the directories to the disk. Looking alone is not enough: after a crash the
  rename can be visible and still get lost in a power failure, and nothing writes it at `open`.
- **Back to "draft"** only after a publish that returned an error other than `DraftNotFound`, while the task still holds the state. When the
  storage itself has failed (`Io`, `Full`), the state stays "publishing" and the publish is repeated later: the error may have come after the
  swap.

## Addendum: the path that `edge` gets (2026-12-24, #492)

The table above says which paths reach `edge`. Caddy compares a cleaned path, without regard to upper case, `%2f` or `/x/../`, but it passed on the one
of the client. So `edge` got `/authorize%2f..%2f.stuffcloud/report` as it was, and a server that reads such a path in another way could have
found another route in it. Now Caddy writes the path out before it passes the request on: `edge` gets exactly `/.stuffcloud/report`, `/.stuffcloud/unlock`
or `/.stuffcloud/view`, with the query of the client. `/authorize` was a fixed path before; the path of the visitor is in `X-Forwarded-Uri`, unchanged, and is
data there, not a route.

## Addendum: texts have kinds of their own (2026-12-25, #51)

The kind of decision 2 can also be `text` or `text-pictures` in the place of `anonymous` or `account`: a text of an account, which has headers of its own
([ADR 0068](0068-pictures-in-texts.md)). Where two files are left for one site, the stricter headers count after visibility and protection. A request costs up to 14 lookups for the route.
