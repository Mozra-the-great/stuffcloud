# stuffcloud

Work in progress. Licensed under the GNU General Public License v3.0, see [`LICENSE`](LICENSE).

Self-hosted toolbox (tools that run in the browser) plus one-click static hosting.
Backend in Rust, frontend in Svelte; the plan is in [`docs/SPEC.md`](docs/SPEC.md) and the
reasons behind the core choices are in the [architecture decision records](docs/adr/README.md).
So far the repository holds the frozen design reference (`docs/design/`; kern is the design source), the first Rust
crate, `crates/core` (path and subdomain validation), with its full test pipeline,
and the frontend workspace scaffold in `web/` (Svelte + Vite, TypeScript strict).

## Development

- Branch from `main` (`feat/...`, `fix/...`), open a PR; direct pushes to `main` are blocked.
- Required checks: `build`, `workflow-lint`, `gitleaks`, `claude-review`.
- Rust: toolchain pinned in `rust-toolchain.toml`. Before a PR run
  `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace`; CI additionally runs coverage (95 % floor), mutation
  testing, fuzzing and `cargo-deny` (commands in [`CLAUDE.md`](CLAUDE.md)).
- Frontend (`web/`): Node 24 (`web/.nvmrc`) and pnpm (pinned by `packageManager`; run
  `corepack enable` once). In `web/`: `pnpm install && pnpm lint && pnpm typecheck &&
  pnpm test && pnpm build`; `pnpm --filter @stuffcloud/web dev` starts the dev server.
  Nothing in the Rust workspace or its CI jobs depends on Node or pnpm.
- See [`CONTRIBUTING.md`](CONTRIBUTING.md) and [`SECURITY.md`](SECURITY.md).

## Running it for others

What an operator has to do for the privacy page and the imprint, and which cookies exist:
[`docs/PRIVACY-AND-LEGAL.md`](docs/PRIVACY-AND-LEGAL.md).

What the reverse proxy and the app do about slow clients and floods: [`docs/CONNECTIONS.md`](docs/CONNECTIONS.md).

## Local development stack

One command starts the stack with the zone layout of production, on plain HTTP for browsers and only
reserved names (`*.localhost`, RFC 6761: browsers resolve them to the loopback address, no DNS
or hosts-file entry needed). Needs Docker Engine 26 or newer with the compose plugin.

```sh
docker compose -f compose.dev.yml up --build     # or: export COMPOSE_FILE=compose.dev.yml
```

| URL | What |
|---|---|
| <http://stuff.localhost:8080> | the web app (static build; every path that is not an asset falls back to `index.html`, so deep links such as `/tools/<id>` work); `/api/*` goes to the API (`app`), for example <http://stuff.localhost:8080/api/v1/openapi.json> |
| <http://internal.sites.localhost:8080>, <http://public.sites.localhost:8080>, <http://anonymous.sites.localhost:8080> | three made-up sites (`docker/caddy/sites`), one of each kind; the site base itself and every other name are `404`. `public` shows the warning page first |
| `http://<name>.hosted.localhost:8080` | the sites you make yourself, see "Hosting a site" below |
| <http://mail.localhost:8080> | Mailpit web UI; SMTP is `mailpit:1025` inside the stack and `127.0.0.1:1025` on the host; the app sends its mail there (the `smtp` group of the dev bootstrap file) |

The app address and the site base are different registrable names, so app and sites are
cross-site. Setting `STUFFCLOUD_SITES_BASE=stuff.localhost` in `.env` puts the sites below the
app address (the shared-domain layout of ADR 0009) to try it. All variables are documented in
[`.env.example`](.env.example); every one has a default, `.env` is optional and git-ignored,
and secrets never go into either file (later: `*_FILE` variables pointing into `secrets/`,
which is git-ignored too).

**Cookie isolation check (manual).** A cookie set on the app origin must never reach a site
origin:

1. Open <http://stuff.localhost:8080/__dev/set-cookie>. The response sets a host-only cookie.
2. Open <http://stuff.localhost:8080/__dev/echo-cookie>: the page lists `stuffcloud_dev_probe=app`.
3. Open `http://anything.sites.localhost:8080/__dev/echo-cookie`: the cookie list is empty.

`scripts/ci/dev_stack_smoke.py` runs the same steps; the `__dev` routes exist only in the dev
Caddyfile. The real session cookies use the `__Host-` prefix (ADR 0009).

**Tunnel listener.** Caddy has two listeners (ADR 0009 decision 5). The tunnel listener (port
8090) is not published; try it from the container `connector`, which stands in for the connector of a tunnel. It serves
public sites; every other name gets the same `404` as a name that does not exist:

```sh
docker compose -f compose.dev.yml exec connector curl -si --cacert /etc/connector/root.crt \
  --connect-to ::caddy:8090 -H 'Host: public.sites.localhost' https://tunnel.stuffcloud.internal:8090/
```

It speaks TLS 1.3 only. The certificate comes from an authority that Caddy makes at its first start and renews itself; the connector gets
the root certificate, one file out of the volume of Caddy, and checks what it sees against it. On a real server cloudflared needs
`originServerName: tunnel.stuffcloud.internal` and `caPool` with the path of that file, and never `noTLSVerify`. It has to start after Caddy and
run as the user that owns the file. All of it, and what happens with empty volumes:
[ADR 0051](docs/adr/0051-tls-to-the-tunnel-listener.md).

**How a site is switched on.** Caddy's rules (headers, content types, listeners) are generated and the same for every
instance (`docker/caddy/serving.caddy`). It serves the files of `<name>` only while there is an empty file
`<name>.<kind>` in the routes directory, and it looks for that file at every request
([ADR 0049](docs/adr/0049-how-caddy-learns-which-sites-exist.md)). Rename
`docker/caddy/sites/routes/public.public-account` to `public.internal-account` and the tunnel listener stops serving the site at
once. `tests/serving` checks all of this against a real Caddy without Docker:
`STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving` (Linux, about four minutes; it needs
the app and `edge` too: `cargo build -p stuffcloud-app -p stuffcloud-edge`, or their paths in `STUFFCLOUD_APP` and `STUFFCLOUD_EDGE`).
What browsers make of it: `STUFFCLOUD_CADDY=/path/to/caddy pnpm --filter @stuffcloud/web e2e:serving` from `web/`.

On a real server `app` writes these files: set `STUFFCLOUD_ROUTES_DIR` to a directory that exists, writable for `app` and read-only
for Caddy ([ADR 0050](docs/adr/0050-routes-follow-the-database.md)). The database decides what is in it, so files made by hand
disappear. Host commands (`stuffcloud-app zone ...`) need the same variable, and warn without it.

**Hosting a site.** Sites need three things: a zone, `STUFFCLOUD_ROUTES_DIR`, and `STUFFCLOUD_SITES_DIR`, a directory that exists,
writable for `app` alone and read-only for Caddy, which runs with the group of `app` ([ADR 0057](docs/adr/0057-hosting-in-the-running-app.md)).
It cannot be the data directory, nor inside or around it, because Caddy would get the database. Nor can it overlap with the
directory of the routes. `STUFFCLOUD_SITES_RESERVE_MB` (default 1000) is what uploads leave free on its disk. The directory and
the database have the same id, so another or an empty one is refused later ([SPEC 11](docs/SPEC.md#11-operations) says how to change it). Without the directory nobody can host, and
the answer of the API says so. In the dev stack both are set, and Caddy serves the zone `hosted.localhost`. There is no page for it yet
(#58), so this is the way with the API; a token works from anywhere, and the secret is shown once:

```sh
app="docker compose -f compose.dev.yml exec -T app /usr/local/bin/stuffcloud-app"
$app zone put hosted.localhost < docker/app/zone.dev.json
$app service-account put deploy user
$app token put deploy laptop --scope sites:read --scope sites:write   # the secret is in the answer
api=http://stuff.localhost:8080/api/v1/sites/hosted.localhost/garden
curl -X PUT  -H "Authorization: Bearer $SECRET" --json '{"visibility":"internal"}' $api
curl -X POST -H "Authorization: Bearer $SECRET" $api/versions            # meta.version.id is $VERSION
curl -T index.html -H "Authorization: Bearer $SECRET" $api/versions/$VERSION/files/index.html
curl -X POST -H "Authorization: Bearer $SECRET" --json '{"lifetime":"1d"}' $api/versions/$VERSION/publish
```

A whole folder goes up as one ZIP archive with `index.html` at its top. It becomes a new version (or none, and the answer says which entry is wrong), which is published
like the other:

```sh
curl -X POST -H "Authorization: Bearer $SECRET" -H "Content-Type: application/zip" --data-binary @site.zip $api/archive
```

A password for the site, which `edge` asks for from then on ([docs/EDGE.md](docs/EDGE.md) says what a deployment needs for it). Removing it is a `DELETE`:

```sh
curl -X PUT -H "Authorization: Bearer $SECRET" --json '{"password":"tomatoes in may"}' $api/password
```

Or a text instead of files: one request renders, stores and publishes it, on a site that has no files yet. `GET` on the same address returns it for editing. With
`"pictures":true` its page loads the pictures of Markdown files from their own servers, if the admin allows it; those servers learn the address of every reader. With `"once":true` the text can be read once: its page asks first, and after the first
visitor who confirms it is gone for good ([docs/EDGE.md](docs/EDGE.md) says what a deployment needs for it):

```sh
curl -X PUT -H "Authorization: Bearer $SECRET" --json '{"title":"Notes","files":[{"name":"notes.md","content":"# Tomatoes"}],"pictures":false,"once":false}' $api/text
```

A text has at most 50 files, 1 MB each and 2 MB together. The settings group `texts` (admin area, API or `stuffcloud-app settings put texts`) changes that, up to 200 files and 10 MB. **Larger texts need more memory of the
server**: up to 40 MB for each 1000 above 2000 in `text_kilobytes`, so about 0.3 GB more at 10000 ([ADR 0067](docs/adr/0067-texts-as-sites.md) has the numbers). With the defaults the app takes up to 0.3 GB when everybody
stores and reads the largest texts at once. The image of the app sets `MALLOC_ARENA_MAX=2` for that; set it too when you run the program without the image. A proxy in front of the app must let bodies of three times the size through, and a page of
10 MB takes a browser a few seconds:

```sh
echo '{"max_files":50,"file_kilobytes":5000,"text_kilobytes":5000,"pictures":true}' | stuffcloud-app settings put texts
```

Every upload needs a `Content-Length`; `curl -T <file>` sends one. The app takes a site offline when its time is over and deletes it after the
grace, both within a minute. It drops a new version that nobody has touched for 7 days. While `STUFFCLOUD_SITES_DIR` is not set nobody deletes files, so
accounts that have some cannot be deleted ([what to do](docs/ACCOUNT-DATA.md#while-hosting-is-switched-off)). `stuffcloud-app site list|get|take-down|delete|set-password|remove-password|set-edit-link|remove-edit-link` is for the
operator: it changes the database and what is served, and the running app deletes the files. Watch `stuffcloud_site_storage_closed`,
`stuffcloud_site_storage_unsettled` and `stuffcloud_site_removals_oldest_seconds` in `/metrics`: all three should be 0 or small.
`/metrics` needs no login and is not behind Caddy: a scraper reaches it on the port of the app, inside the container network. Do not publish that port.

**The API.** `app` (`crates/app`, image from `docker/app/Dockerfile`) serves `/api/v1` behind
Caddy; it is not published on the host. On its first start it applies
`docker/app/bootstrap.dev.json` once (the settings groups `reserved-names`, `signup` (open, so you
can register an account) and `smtp` (Mailpit)), so
<http://stuff.localhost:8080/api/v1/settings/reserved-names> answers with data right away. Writes
answer `401` until accounts exist (A-02); errors are RFC 9457 problem documents
([`docs/api/problems.md`](docs/api/problems.md)). Without Docker, from the repository root:

```sh
mkdir -p target/dev-data
STUFFCLOUD_APP_URL=http://stuff.localhost:8000 STUFFCLOUD_DATA_DIR=target/dev-data \
  STUFFCLOUD_LOG_FORMAT=text cargo run -p stuffcloud-app
curl -s http://127.0.0.1:8000/readyz
```

**Mail.** E-mail is optional (ADR 0015): without the settings group `smtp` the app sends nothing,
`GET /api/v1/features` says `"mail": false` and an admin hands out reset links. In the dev stack the
group points at Mailpit, so a reset mail can be tried end to end: register an account (sign-up is open
in the dev stack), `POST /api/v1/auth/password-reset/request` with `{"login": "<name or address>",
"language": "de"}` (with the CSRF headers of every anonymous write), open Mailpit, copy the link; the
smoke test does exactly this. For a real server write the group with `PUT /api/v1/settings/smtp`
from a browser session that confirmed its password or a passkey in the last five minutes (never with an API token,
ADR 0026; or in the bootstrap file) (`security` `starttls` or `tls`; the password as `{"ref": "STUFFCLOUD_SECRET_SMTP"}`, the name of a
variable or, with `_FILE`, a file in the app's environment, or as `{"value": "..."}`, see the next
paragraph; a private CA goes into `SSL_CERT_FILE`).
A reset mail waits in memory and is retried after
15 seconds, 1, 5 and 15 minutes; a restart drops what waits. The mails about changes to how somebody
signs in wait in the database and survive a restart.
The bootstrap file is applied once: run `docker compose -f compose.dev.yml down --volumes` to see a
changed one.

**Single sign-on** (ADR 0043, optional): log in with accounts of your own OpenID provider, the settings group `oidc`.
How to set it up: [docs/OIDC.md](docs/OIDC.md).

**Secrets entered through the API** (ADR 0010, optional). With a secrets key the SMTP password and the client secret of `oidc` can be
sent as `{"value": "..."}`: it is stored encrypted and never shown again (`GET` answers
`{"stored": true}`). Without a key only references work. The same key encrypts the secrets of the
authenticator apps (TOTP) of all accounts; without one they are stored in plain text, and the app
warns about it at every start.

1. Make a key and keep it where the database and its backups are not:
   `(umask 077; stuffcloud-app secrets generate-key 2026-12 > secrets.key)`. The name is yours
   (`a-z`, `0-9`, `-`). The file must be readable for the user the app runs as and nobody else.
2. Point `STUFFCLOUD_SECRETS_KEY_FILE` at the file and restart. `stuffcloud-app secrets status`
   (or `GET /api/v1/admin/secrets`) shows the keys and which secrets cannot be used, and why.
3. Back the key up, apart from the database: a backup of the database cannot be opened without it. If
   the key is lost, the app still starts, mail is off, and the password has to be entered again. The
   same happens when the mail server is changed directly in the database instead of through the API.
   **Check the mail server first** (`host`, `port`, `security`), then enter the password: whoever can
   write to the database may have put their own server there, and a new password is sent to it.

**Losing the key locks people out of their authenticator app.** Codes are then answered with "the
server cannot check codes" (`second-factor-unavailable`). The ways back, best first:

- Restore the key file and restart: nothing is lost.
- The key is gone for good: **first** make a new one, with a name that no key had before (step 1), put
  it into the key file and restart. Only then does each person sign in with a recovery code or a passkey, remove
  the authenticator and set it up again. While `STUFFCLOUD_SECRETS_KEY_FILE` names a file that is missing
  or not valid, nobody can set one up, so whoever removed theirs would be left without a second factor.
- For somebody without recovery codes, `stuffcloud-app 2fa-reset <login>` on the host switches the
  second factor off. It needs no key; a new authenticator does.

When the log or `secrets rewrap` says that TOTP secrets are in plain text although the app had encrypted
all of them, something else wrote to the database. They are encrypted, but find out who did that.

The first start with a key encrypts the authenticator secrets that are there and removes their plain
text from the database file (it rewrites the file once, so leave as much free disk space as the
database has, and memory for one copy). `secrets status` shows it: `totp.plain_text` is 0 and
`totp.plain_text_in_file` is `false`. Backups and snapshots from before still hold the plain text:
delete them, or have the accounts set up their authenticators again.

To replace a key, put the new line, with a name that no key had before, **above** the old one, restart, run `stuffcloud-app secrets rewrap`
(safe to repeat), and remove the old line when `secrets status` shows no secret under it. Keep the old
key as long as you may restore a backup from before. If a key leaked, also change the passwords
themselves at their providers.

**Reverse proxy.** Behind Caddy (or any proxy) the app sees the proxy's address, so the login
throttles would count every client as one: 20 failed logins by anyone would slow down everyone. Set
`STUFFCLOUD_TRUSTED_PROXIES` to the proxy's address or network in every such deployment; then the
app reads the client from `X-Forwarded-For` (the right-most untrusted entry) and trusts nothing
else. `compose.dev.yml` gives Caddy the fixed address `198.51.100.10` and lists only that. List
every proxy between the clients and the app, but no network that clients are in. The app recognises
a proxy that is missing from the list: without the variable every private or loopback peer, with it
any peer that sends forwarding headers without being listed (the proxy got a new address), and a
listed proxy that sends no usable `X-Forwarded-For` or has an unlisted one in front of it, if it
passes the chain on. Caddy does not by default: it drops the `X-Forwarded-For` it receives and names
its own peer, so a second proxy in front of it looks like one client to the app, without a warning.
With two proxies in a row, name the outer one in Caddy's global option `servers { trusted_proxies
static <address> }` and both in `STUFFCLOUD_TRUSTED_PROXIES`. A proxy that asks for a password itself (Basic
Auth) does not go together with the edit links of texts: both use the header `Authorization`, so the page `/edit`
probably does not work behind it, and neither do API tokens. For a request through a proxy it
recognises as missing no address is exempt from the per-account rule, and the app logs a warning
that "STUFFCLOUD_TRUSTED_PROXIES does not list" every proxy (once an hour; without the variable only
for requests with forwarding headers). The smoke test proves that a client inside the Caddy
container is still checked while the host is throttled.

**Sites without an account.** A zone can allow them (`anonymous_hosting`, off by default; [ADR 0083](docs/adr/0083-sites-without-an-account.md)),
and then only for clients with an address of the local network, with the page `/upload` or the API. Behind a proxy that needs `STUFFCLOUD_TRUSTED_PROXIES`: without it, or
with a proxy that is missing from it, nobody hosts without an account. A second proxy in front of Caddy that is not in Caddy's `trusted_proxies`
has the same effect: the snippet `stuffcloud_app` marks every request that has forwarding headers and comes from a proxy Caddy does not know, or
from a known one that sends others but no usable `X-Forwarded-For`. Enter the proxy as above, in Caddy and in `STUFFCLOUD_TRUSTED_PROXIES`, and local clients behind it host again. With another
web server than Caddy, let it append to the `X-Forwarded-For` it receives instead of replacing it, or the app cannot see the proxy in front.
The mark comes from the snippet only: whoever writes a `reverse_proxy` to the app of their own instead of importing `stuffcloud_app` has none, and a second proxy
stays unseen. **Every listed proxy has to set `X-Forwarded-For` itself or append to it.** One that passes on what the client wrote lets everybody choose
their address. The app refuses when `X-Real-IP`, `True-Client-IP`, `X-Client-IP`, `X-Original-Forwarded-For` or `Forwarded` name somebody who is not local, but a proxy
that writes no header of its own cannot be detected.
Clients with an address of `100.64.0.0/10`, which providers share among their customers, do not count as local, and neither do
those with a global IPv6 address. When they are yours, enter their networks: `networks` in the settings group `anonymous-sites`, also in the admin area
under "Sites without an account" ([ADR 0085](docs/adr/0085-local-networks-and-texts-without-an-account.md)), for example `["2001:db8:12::/48", "100.64.0.0/10"]`.
**Enter only networks of your own**, and take a prefix out again when your provider gives you another one. Leave `100.64.0.0/10` out when your
provider uses it for its customers and they can reach the server. A network on the internet that is wider than /16 (IPv4) or /48 (IPv6) is refused.
The list changes nothing about proxies: each one still has to be entered as above.

The app cannot see everything. Never lead a tunnel to its address, and mind two cases in which strangers look like clients in the local network:

- A tunnel or proxy that sends no forwarding header at all, for example one that passes TCP connections on. Cloudflare's says who asks, and is refused.
- Docker's userland proxy, which replaces the address of the client by the gateway of the container network. That happens when a port is published on an
  IPv6 address and the network of the container has IPv4 only: then everybody who reaches the machine over IPv6 looks local. Give the network IPv6
  (`enable_ipv6: true`), or publish the port on the IPv4 address of the local network only (`192.0.2.5:443:443` instead of `443:443`), and close it for
  the internet in the firewall. Rootless Docker and Podman can do the same with every client. To check, open `/api/v1/anonymous-hosting` from outside
  the local network: it must not answer, or say `"available": false`.

**The first admin.** `STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN` and `STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE`
(a file, for example a Docker secret, rather than `_PASSWORD` in the environment) create it on the
first start; remove both from the deployment afterwards (later starts ignore them and say so). A password that is
easy to guess, such as `password1234` or the address of the instance, stops the first start (ADR 0076). A
reset link for an admin account comes only from the host: `stuffcloud-app reset-link <login>`.
Accounts are managed in the admin area (`/admin/users`), through the API (`/api/v1/admin/users`) or on the host: `stuffcloud-app user
list|get|put ...` shows them, changes a role and disables or enables one (ADR 0033). A person gets a copy of their data, with the files of their sites, and deletes
their account over the API; for somebody who asks you, `stuffcloud-app user export <login>` and `user delete <login>` do it
([docs/ACCOUNT-DATA.md](docs/ACCOUNT-DATA.md): what is stored, for how long, and why a deletion does not reach your backups).
A new password removes no passkey and no link with a sign-in provider: when an account was in other hands, look at `stuffcloud-app
passkey list <login>` and `identity list <login>`, and remove what its owner does not know (`passkey delete`, `identity unlink`).
`stuffcloud-app session list <login>` shows since when and how somebody is signed in, `session end <login> <id>` ends one, and `session end-all <login>` all of them
without disabling the account (with `--revoke-tokens` and `--end-edit-links` those go too); an admin does the last at `/admin/users` (ADR 0075).
Only that also forgets the wrong confirmations that were tried in these sessions: a command on the host does not reach the memory of the running server.
An account that was an admin keeps getting reset links only from the host; `stuffcloud-app user
allow-reset-links <login>` ends that (ADR 0037).
An admin asks admins or everybody for a second factor at `/admin/second-factor` (off by default, ADR 0077): whoever has none sets one up after the next login and does nothing else before. The admin needs one first; on the host
`echo '{"required_for": "everybody", "deadline_days": 30}' | stuffcloud-app settings put second-factor` works without, and `stuffcloud-app settings delete second-factor` takes it back.
Look at `stuffcloud-app secrets status` before: with a secrets key that is configured but not usable nobody can set up an authenticator app, and where the app address
cannot have passkeys either (an IP address, or `http://`), everybody without a factor is held. Then repair the key file and restart, or delete the setting on the host.
Whoever has set up none after `deadline_days` (30 by default, counted while the app runs) is locked until an admin gives new time in the list of accounts, or
`stuffcloud-app user release <login>` does on the host (ADR 0080). An admin is locked only while another admin who can log in is in time or has a factor, and one that nobody uses counts too:
when that one cannot help, `user release` on the host does.
With single sign-on an admin can restrict an account to the login through the provider, in the list of accounts or with `stuffcloud-app user sign-in <login> provider-only`:
everything else it could log in with is removed, and whoever is locked at the provider is out here a week after the last login there (ADR 0081, [docs/OIDC.md](docs/OIDC.md#accounts-for-the-provider-only)).
`stuffcloud-app user sign-in <login> any` lifts it, also when the provider is gone; then `reset-link <login>` gives a password.

An admin switches tools off at `/admin/tools`. On the host, settings groups are read and written with `stuffcloud-app settings get|put|delete <group>`; `put` reads the
JSON document of the API from stdin, for example `echo '{"disabled": ["jwt"]}' | stuffcloud-app settings put
tools` for the same (ADR 0038). When a script or playbook writes a group, add `--managed true` (in the
API `?managed=true`): the group then says that a change by hand lasts only until the next run. Nothing is refused.
`stuffcloud-app invitation list|create|revoke` manages the invitations to register; `create` prints the link once.
`stuffcloud-app audit list` reads the audit log (ADR 0035); its rows are removed after
`STUFFCLOUD_AUDIT_RETENTION_DAYS` (default 365).

**Automation without a browser** (ADR 0023). `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE` names a file with
a secret you made (`sct_` and 64 hex digits of 32 random bytes, for example
`printf 'sct_%s' "$(openssl rand -hex 32)"`); the first start creates the service account
`automation` (role `admin`) with that token, stored as its hash, expiring after 90 days
(`_LOGIN`, `_SCOPES`, `_DAYS` change that). Make the file readable only for the user the app runs as
(`chmod 600`; the app warns otherwise) and remove it after the first start, which is the only one
that needs it: a later start ignores the variable, whether the file is gone, empty or unreadable (the
last two with a warning). A secret file is at most 4096 bytes. An instance that was started with the
example secret of the API documentation revokes that token at its next start and logs an error; make
a new one on the host with `stuffcloud-app token put <account> <name> --scope <scope> --expires
<YYYY-MM-DDTHH:MM:SSZ>` (a token with an admin scope needs `--expires`). Clients send
`Authorization: Bearer <secret>`. Tokens and service accounts are managed through the API
(`/api/v1/tokens`, `/api/v1/admin/...`) or on the host: `stuffcloud-app token
list|get|put|rotate|revoke ...` and `stuffcloud-app service-account list|get|put|delete ...` print
the same JSON documents; a secret is shown once, never passed as an argument. These commands
write nothing before the first start has succeeded, because the first admin, the token and the
settings of the bootstrap are only created in an empty database.

Every variable is listed in `crates/app/src/config.rs`; secrets are also read from a file with
the `_FILE` suffix. After a handler change regenerate the OpenAPI document and the client
(CI job `openapi` fails otherwise):

```sh
cargo run -q -p stuffcloud-app -- openapi > docs/api/openapi.json
cd web && pnpm --filter @stuffcloud/api-client generate -- --input ../../../docs/api/openapi.json
```

**Resource baseline of `app`** (CI job `dev-stack`, `docker stats` after the smoke test, idle
apart from it, 2026-11-19): about 2.4 MiB
memory, 0 % CPU, 6 threads (Caddy: 12 MiB, Mailpit: 9 MiB). The numbers are printed in every run
(step "Resource baseline"); the production compose of T-26 sets limits with headroom above them.

**After changing the web app** run the first command again (`--build`). For UI work with hot
reload use `pnpm --filter @stuffcloud/web dev` in `web/`; the stack is for the proxy, the zones
and the services around it.

**Reset the data.** `docker compose -f compose.dev.yml down --volumes` stops the stack and
deletes its named volumes: the database of `app` (volume `app-data`, so the bootstrap file is
applied again on the next start), the files and routes of the sites made through the API (volumes
`site-files`, `site-routes` and `edge-file`, so those sites are gone), and the storage of Caddy (volume `caddy-data`,
so Caddy makes a new certificate authority for the tunnel listener on the next start,
[ADR 0051](docs/adr/0051-tls-to-the-tunnel-listener.md)). Reset `app-data` and `site-files` together:
the app does not use an empty storage while its database knows sites with files. Caddy's configuration directory and Mailpit's
messages live on tmpfs mounts and are gone whenever a container is recreated.

**Login through authentik.** `compose.authentik.yml` is a stack of its own that tests the login against a real authentik;
[`docs/OIDC.md`](docs/OIDC.md#test-against-a-real-authentik) says how to run it.

**Hardening is enforced.** Every service runs as an unprivileged user with a read-only root
filesystem, all capabilities dropped and `no-new-privileges`, has a health check, and every image
is pinned by tag and digest; published ports bind to the loopback address. CI job `dev-stack`
(`scripts/ci/check_container_hardening.py`) checks every compose file and Dockerfile in the
repository, so a new service or image is covered without registering it, and checks the running
containers again. A new service copies the `x-hardened` block in `compose.dev.yml`. `app` runs from a
distroless image without a shell (its health check is `stuffcloud-app healthcheck`); `edge` has
its own (`docker/edge/Dockerfile`), with a health check of the same kind and a user of its own ([docs/EDGE.md](docs/EDGE.md)).
