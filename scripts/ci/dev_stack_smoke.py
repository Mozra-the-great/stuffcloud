#!/usr/bin/env python3
"""Smoke test of the running local development stack (compose.dev.yml), stdlib only.

    docker compose -f compose.dev.yml up --build --wait
    python3 scripts/ci/dev_stack_smoke.py

Checks, against the published LAN port (names are resolved to the loopback address by this
script, no DNS or hosts entry needed):

- the web app answers on the app address, a deep link gets the index fallback, a missing
  asset is a 404 and a real asset is cached for good (ADR 0011, decision 3); each of them, the
  service worker and that 404 carry exactly the header set `app` of docs/security/hosting.md
- the API (`app`) answers through Caddy: the settings group the dev bootstrap file created,
  with an ETag and the security headers; the OpenAPI document; a write without `Origin` or
  from a site origin is refused as cross-site (403), the session endpoint hands out a
  `__Host-` CSRF cookie without `Domain`, and a write that passes the CSRF checks is refused
  with a 401 problem document (nobody can log in yet); an unknown API path is a 404 problem
  document;
  the probes of `app` are not reachable from outside
- the three made-up sites answer, the site base itself and other names do not
- a site made with an API token is served when it is published and not before, and not after its deletion
- with a password, `edge` asks for it on both listeners, lets in whoever knows it, and slows only the client down that guesses
  (so Caddy believes the connector's `Cf-Connecting-Ip`); it runs as another user than `app`, which cannot change the file
- a cookie set on the app origin is not sent to a site origin (acceptance criterion of F-04)
- the tunnel listener (from the container `connector`, it is not published) serves `public.<site base>`
  and answers every other name exactly like a name that does not exist (ADR 0009); it refuses plain
  HTTP, its certificate is refused by a client that does not know its authority, and the connector has the
  certificate of that authority and nothing else of Caddy's storage (ADR 0051)
- Mailpit takes a message over SMTP and shows it through the Caddy route
- the password reset mail (A-10): an account registers (the dev bootstrap file opens sign-up), asks
  for a reset link by e-mail, the mail arrives in Mailpit in German with a link that redeems
  and the new password logs in (failed attempts would count against the client address of the
  login throttle check below, so none is made here)
- a container that is not Caddy cannot name its client (#342): failed logins sent straight to `app`
  from the Mailpit container, each with another forged `X-Forwarded-For`, share the one count of
  that container and run into a wait; with a trust that covers the whole network they would not
- the login throttle counts each client behind Caddy on its own (#146): failed logins from the
  host run into a wait, and while it lasts a login from another client (inside the Caddy
  container) is still checked; runs last, because it leaves the host's address throttled

Settings come from the same variables as the stack (`.env.example`). Exit code 0 when every
check passed, 1 otherwise.
"""
from __future__ import annotations

import http.cookiejar
import json
import os
import pathlib
import re
import secrets
import smtplib
import socket
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable
from email.message import EmailMessage

APP_HOST = os.environ.get("STUFFCLOUD_APP_HOST", "stuff.localhost")
SITES_BASE = os.environ.get("STUFFCLOUD_SITES_BASE", "sites.localhost")
MAIL_HOST = os.environ.get("STUFFCLOUD_MAIL_HOST", "mail.localhost")
HTTP_PORT = int(os.environ.get("STUFFCLOUD_HTTP_PORT", "8080"))
SMTP_PORT = int(os.environ.get("STUFFCLOUD_SMTP_PORT", "1025"))
COMPOSE_FILE = os.environ.get("COMPOSE_FILE", "compose.dev.yml")

FAILURES: list[str] = []


def _loopback_only(real: Callable[..., object]) -> Callable[..., object]:
    """Resolve every name to the loopback address; `*.localhost` needs no resolver then."""

    def resolve(host: object, *args: object, **kwargs: object) -> object:
        return real("127.0.0.1", *args, **kwargs)

    return resolve


socket.getaddrinfo = _loopback_only(socket.getaddrinfo)  # type: ignore[assignment]


class Response:
    def __init__(self, status: int, headers: dict[str, str], body: str) -> None:
        self.status, self.headers, self.body = status, headers, body


def direct_opener(*handlers: urllib.request.BaseHandler) -> urllib.request.OpenerDirector:
    """An opener that ignores proxy settings of the environment (the stack is on loopback)."""
    return urllib.request.build_opener(urllib.request.ProxyHandler({}), *handlers)


class Unredirected(urllib.request.HTTPRedirectHandler):
    """Gives a redirect back as an `HTTPError` instead of following it."""

    def redirect_request(self, *args: object, **kwargs: object) -> None:
        return None


def get(url: str, opener: urllib.request.OpenerDirector | None = None) -> Response:
    request = urllib.request.Request(url, headers={"User-Agent": "stuffcloud-dev-smoke"})
    try:
        with (opener or direct_opener()).open(request, timeout=15) as reply:
            return Response(reply.status, {k.lower(): v for k, v in reply.headers.items()}, reply.read().decode("utf-8", "replace"))
    except urllib.error.HTTPError as err:
        return Response(err.code, {k.lower(): v for k, v in err.headers.items()}, err.read().decode("utf-8", "replace"))


def url(host: str, path: str = "/") -> str:
    return f"http://{host}:{HTTP_PORT}{path}"


def check(name: str, ok: bool, detail: str = "") -> None:
    print(f"{'ok  ' if ok else 'FAIL'} {name}" + (f" ({detail})" if detail and not ok else ""))
    if not ok:
        FAILURES.append(name)


TUNNEL_ORIGIN = "https://tunnel.stuffcloud.internal:8090"


def in_connector(*command: str) -> subprocess.CompletedProcess[str]:
    """A command in the container that stands in for the tunnel connector."""
    return subprocess.run(
        ["docker", "compose", "-f", COMPOSE_FILE, "exec", "-T", "connector", *command],
        check=False, capture_output=True, text=True, timeout=60,
    )


def tunnel(host: str, path: str = "/") -> str:
    """Raw HTTP answer (status line, headers, body, without Date) of the tunnel listener."""
    done = in_connector(
        "curl", "--silent", "--show-error", "--include", "--http1.1", "--cacert", "/etc/connector/root.crt",
        "--connect-to", "::caddy:8090", "--header", f"Host: {host}", TUNNEL_ORIGIN + path,
    )
    if done.returncode != 0:
        raise RuntimeError(f"docker compose exec failed: {done.stderr.strip()}")
    return "\n".join(line for line in done.stdout.replace("\r", "").split("\n") if not line.lower().startswith("date:"))


def app_header_set() -> dict[str, str]:
    """The set `app` of docs/security/hosting.md, section 6.5, names in lower case."""
    document = (pathlib.Path(__file__).resolve().parents[2] / "docs/security/hosting.md").read_text(encoding="utf-8")
    block = document.split("\n```http headers:app\n")[1].split("\n```")[0]
    return {name.lower(): value for name, value in (line.split(": ", 1) for line in block.splitlines())}


def check_app_headers(name: str, reply: Response) -> None:
    """Exactly the set of the app, next to headers that say nothing about security."""
    # `connection`: urllib asks for `close`, and Caddy repeats it.
    neutral = {"connection", "content-type", "content-length", "date", "etag", "last-modified", "accept-ranges", "vary", "cache-control"}
    found = {header: value for header, value in reply.headers.items() if header not in neutral}
    check(f"{name} has the header set of the app", found == app_header_set(), str(found))


def web_app() -> None:
    home = get(url(APP_HOST))
    check("app address serves the index", home.status == 200 and '<div id="app">' in home.body, str(home.status))
    check("index is not cached", "no-cache" in home.headers.get("cache-control", ""))
    check_app_headers("the page", home)
    check_app_headers("the service worker", get(url(APP_HOST, "/sw.js")))

    deep = get(url(APP_HOST, "/tools/does-not-exist-" + secrets.token_hex(4)))
    check("deep link gets the index fallback", deep.status == 200 and deep.body == home.body, str(deep.status))

    missing = get(url(APP_HOST, "/assets/missing.js"))
    check("missing asset is a 404, not the index", missing.status == 404 and '<div id="app">' not in missing.body, str(missing.status))
    check("a missing asset is not cached", missing.headers.get("cache-control") == "no-store")
    check_app_headers("a missing asset", missing)

    script = re.search(r'src="(/assets/[^"]+\.js)"', home.body)
    check("index references a script", script is not None)
    if script:
        asset = get(url(APP_HOST, script.group(1)))
        check("hashed asset is served", asset.status == 200 and "javascript" in asset.headers.get("content-type", ""), str(asset.status))
        check_app_headers("a hashed asset", asset)
        check("hashed asset is cached for good", "immutable" in asset.headers.get("cache-control", ""))



def request(method: str, target: str, body: bytes | None = None, headers: dict[str, str] | None = None) -> Response:
    """Like `get`, for any method."""
    req = urllib.request.Request(target, data=body, method=method, headers={"User-Agent": "stuffcloud-dev-smoke", **(headers or {})})
    try:
        with direct_opener().open(req, timeout=15) as reply:
            return Response(reply.status, {k.lower(): v for k, v in reply.headers.items()}, reply.read().decode("utf-8", "replace"))
    except urllib.error.HTTPError as err:
        return Response(err.code, {k.lower(): v for k, v in err.headers.items()}, err.read().decode("utf-8", "replace"))


def problem_type(reply: Response) -> str:
    try:
        return str(json.loads(reply.body).get("type", ""))
    except (json.JSONDecodeError, AttributeError):
        return ""


def api() -> None:
    names = get(url(APP_HOST, "/api/v1/settings/reserved-names"))
    try:
        document = json.loads(names.body)
    except json.JSONDecodeError:
        document = {}
    check(
        "API serves the settings group from the dev bootstrap file",
        names.status == 200 and document.get("names") == ["intranet", "wiki", "vault"],
        f"{names.status} {names.body[:200]}",
    )
    etag = names.headers.get("etag", "")
    check("API answers with a strong ETag", etag.startswith('"') and etag == document.get("meta", {}).get("etag"), etag)
    check("API responses are not cached", names.headers.get("cache-control") == "no-store")
    check("API responses get HSTS from Caddy", names.headers.get("strict-transport-security") == "max-age=31536000")
    check("API responses do not name the server", "server" not in names.headers and "via" not in names.headers)
    check("API responses forbid framing", "frame-ancestors 'none'" in names.headers.get("content-security-policy", ""))

    spec = get(url(APP_HOST, "/api/v1/openapi.json"))
    check("API serves its OpenAPI document", spec.status == 200 and '"openapi"' in spec.body, str(spec.status))

    document_body = json.dumps({"names": ["other"]}).encode()
    write = request(
        "PUT",
        url(APP_HOST, "/api/v1/settings/reserved-names"),
        body=document_body,
        headers={"Content-Type": "application/json", "If-Match": etag},
    )
    check(
        "API refuses a write without Origin (403 csrf-rejected)",
        write.status == 403 and problem_type(write).endswith("#csrf-rejected"),
        f"{write.status} {write.body[:200]}",
    )

    session = get(url(APP_HOST, "/api/v1/auth/session"))
    try:
        state = json.loads(session.body)
    except json.JSONDecodeError:
        state = {}
    token = str(state.get("csrf_token", ""))
    set_cookie = session.headers.get("set-cookie", "")
    attributes = [part.strip().lower() for part in set_cookie.split(";")[1:]]
    check(
        "session endpoint answers anonymously with a CSRF token",
        session.status == 200 and state.get("authenticated") is False and len(token) == 64,
        f"{session.status} {session.body[:200]}",
    )
    check(
        "CSRF cookie is a __Host- cookie without Domain",
        set_cookie.startswith(f"__Host-stuffcloud-csrf={token};")
        and {"path=/", "secure", "httponly"} <= set(attributes)
        and not any(attribute.startswith("domain") for attribute in attributes),
        set_cookie,
    )
    csrf = {
        "Content-Type": "application/json",
        "If-Match": etag,
        "X-CSRF-Token": token,
        "Cookie": f"__Host-stuffcloud-csrf={token}",
    }
    foreign = request(
        "PUT",
        url(APP_HOST, "/api/v1/settings/reserved-names"),
        body=document_body,
        headers={**csrf, "Origin": f"http://site.{SITES_BASE}:{HTTP_PORT}"},
    )
    check(
        "API refuses a write from a site origin (403 csrf-rejected)",
        foreign.status == 403 and problem_type(foreign).endswith("#csrf-rejected"),
        f"{foreign.status} {foreign.body[:200]}",
    )
    anonymous = request(
        "PUT",
        url(APP_HOST, "/api/v1/settings/reserved-names"),
        body=document_body,
        headers={**csrf, "Origin": f"http://{APP_HOST}:{HTTP_PORT}"},
    )
    check(
        "API refuses a write that passes the CSRF checks without a session (401 problem+json)",
        anonymous.status == 401 and anonymous.headers.get("content-type", "").startswith("application/problem+json")
        and problem_type(anonymous).endswith("#unauthenticated"),
        f"{anonymous.status} {anonymous.body[:200]}",
    )
    missing = get(url(APP_HOST, "/api/v1/does-not-exist"))
    check(
        "unknown API path is a 404 problem+json",
        missing.status == 404 and problem_type(missing).endswith("#not-found"),
        f"{missing.status} {missing.body[:200]}",
    )
    for probe in ("/healthz", "/readyz", "/metrics"):
        reply = get(url(APP_HOST, probe))
        check(f"{probe} of app is not routed from outside", "stuffcloud_http" not in reply.body and '"status"' not in reply.body, reply.body[:100])


def sites() -> None:
    # The rules are tested in tests/serving; here only that the stack uses them.
    for name, title in (("internal", "Internal site"), ("public", "Public site"), ("anonymous", "Anonymous site")):
        site = get(url(f"{name}.{SITES_BASE}"))
        check(f"the {name} site is served", site.status == 200 and title in site.body, str(site.status))
        csp = site.headers.get("content-security-policy", "")
        check(f"the app may frame the {name} site", csp.endswith(f"frame-ancestors 'self' http://{APP_HOST}:{HTTP_PORT}"), csp)
    unknown = get(url("unknown.invalid"))
    check("unknown name is a 404", unknown.status == 404 and "Nothing here" in unknown.body, str(unknown.status))
    for host in (SITES_BASE, f"s{secrets.token_hex(6)}.{SITES_BASE}"):
        check(f"{'the site base' if host == SITES_BASE else 'a random name'} is no site", get(url(host)).body == unknown.body)
    check("site does not serve the app", get(url(f"internal.{SITES_BASE}", "/assets/missing.js")).status == 404)


def on_host(*command: str, document: str = "") -> dict[str, object]:
    """A host command of the app; its answer is never printed, because one of them has a secret."""
    done = subprocess.run(
        ["docker", "compose", "-f", COMPOSE_FILE, "exec", "-T", "app", "/usr/local/bin/stuffcloud-app", *command],
        check=False, capture_output=True, text=True, timeout=60, input=document,
    )
    if done.returncode != 0:
        raise RuntimeError(f"stuffcloud-app {command[0]} {command[1]} failed: {done.stderr.strip()}")
    answer = json.loads(done.stdout)
    if not isinstance(answer, dict):
        raise RuntimeError("the answer is no document")
    return answer


def hosted_site() -> None:
    """A site from the API to the browser: `app` writes the files and the route, Caddy serves them."""
    suffix = secrets.token_hex(4)
    zone = pathlib.Path(__file__).resolve().parents[2] / "docker/app/zone.dev.json"
    on_host("zone", "put", "hosted.localhost", document=zone.read_text(encoding="utf-8"))
    on_host("service-account", "put", f"deploy{suffix}", "user")
    issued = on_host("token", "put", f"deploy{suffix}", "smoke", "--scope", "sites:read", "--scope", "sites:write")
    bearer = {"Authorization": f"Bearer {issued['secret']}"}
    name = f"smoke-{suffix}"
    site, api = url(f"{name}.hosted.localhost"), url(APP_HOST, f"/api/v1/sites/hosted.localhost/{name}")

    def call(method: str, path: str = "", body: bytes | None = None, kind: str = "application/json") -> Response:
        return request(method, api + path, body=body, headers={**bearer, "Content-Type": kind})

    made = call("PUT", body=b'{"visibility": "internal"}')
    check("a site can be made", made.status == 201, f"{made.status} {made.body[:200]}")
    started = call("POST", "/versions", body=b"")
    check("a version can be started", started.status == 201, f"{started.status} {started.body[:200]}")
    if started.status != 201:
        return
    version = "/versions/" + str(json.loads(started.body)["resource"]["meta"]["version"]["id"])
    page = f"<!doctype html><title>{suffix}</title>".encode()
    sent = call("PUT", f"{version}/files/index.html", body=page, kind="application/octet-stream")
    check("a file can be sent", sent.status == 201, f"{sent.status} {sent.body[:200]}")
    check("a version is not served", get(site).status == 404)
    online = call("POST", f"{version}/publish", body=b'{"lifetime": "1h"}')
    check("a version can be published", online.status == 200, f"{online.status} {online.body[:200]}")
    served = get(site)
    check("the site is served", served.status == 200 and suffix in served.body, str(served.status))
    check("the site has the headers of a site", "content-security-policy" in served.headers)
    if online.status == 200:
        reported_site(name)
        site_password(name, page, lambda path, document: call("PUT", path, body=json.dumps(document).encode()))
    deleted = call("DELETE")
    check("the site can be deleted", deleted.status == 200, f"{deleted.status} {deleted.body[:200]}")
    check("a deleted site is not served", get(site).status == 404)
    text_read_once(f"text-{suffix}", bearer)


def site_password(name: str, page: bytes, put: Callable[[str, dict[str, str]], Response]) -> None:
    """The way of a password from the API over the file and `edge` to the visitor. The rules are tested in tests/serving."""
    word = "smoke " + secrets.token_hex(8)
    host = f"{name}.hosted.localhost"
    text = page.decode()

    def enter(word: str) -> Response:
        """What the form sends, on the LAN listener."""
        # No redirect is followed: the answer has the cookie.
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), Unredirected)
        form = urllib.request.Request(
            url(host, "/.stuffcloud/unlock"), data=urllib.parse.urlencode({"password": word}).encode(), method="POST",
            headers={"User-Agent": "stuffcloud-dev-smoke", "Origin": f"http://{host}:{HTTP_PORT}", "Content-Type": "application/x-www-form-urlencoded"},
        )
        try:
            with opener.open(form, timeout=15) as reply:
                return Response(reply.status, {k.lower(): v for k, v in reply.headers.items()}, "")
        except urllib.error.HTTPError as err:
            return Response(err.code, {k.lower(): v for k, v in err.headers.items()}, "")

    given = put("/password", {"password": word})
    check("a site gets a password", given.status == 200, f"{given.status} {given.body[:200]}")
    asked = get(url(host))
    check("a visitor is asked for it", asked.status == 401 and text not in asked.body, str(asked.status))
    check("a wrong password opens nothing", enter(word + "x").status == 403)
    entered = enter(word)
    cookie = entered.headers.get("set-cookie", "").split(";")[0]
    check("the right one lets in", entered.status == 303 and cookie.startswith("__Host-stuffcloud-site="), str(entered.status))
    inside = request("GET", url(host), headers={"Cookie": cookie})
    check("with it the site is served", inside.status == 200 and text in inside.body, str(inside.status))

    def guess(client: str) -> str:
        """The status of a wrong password from the internet, as the connector passes it on."""
        done = in_connector(
            "curl", "--silent", "--output", "/dev/null", "--write-out", "%{http_code}", "--cacert", "/etc/connector/root.crt",
            "--connect-to", "::caddy:8090", "--header", f"Host: {host}", "--header", f"Cf-Connecting-Ip: {client}",
            "--header", f"Origin: http://{host}", "--data-urlencode", "password=wrong", TUNNEL_ORIGIN + "/.stuffcloud/unlock",
        )
        return done.stdout.strip()

    check("an internal site is unknown there, also to the form", guess("192.0.2.7") == "404")
    public = put("", {"visibility": "public"})
    check("a site with a password can be public", public.status == 200, f"{public.status} {public.body[:200]}")
    guesses = [guess("192.0.2.7") for _ in range(8)]
    check("whoever guesses from the internet has to wait", guesses[:5] == ["403"] * 5 and "429" in guesses[5:], str(guesses))
    check("others do not", guess("192.0.2.8") == "403")
    users = {
        service: subprocess.run(
            ["docker", "compose", "-f", COMPOSE_FILE, "top", service], check=False, capture_output=True, text=True, timeout=60,
        ).stdout
        for service in ("app", "edge")
    }
    reached = in_connector("curl", "--silent", "--max-time", "5", "http://edge:8001/healthz")
    check("edge is in a network of its own", reached.returncode == 6, f"curl {reached.returncode}")
    everything = readable_as("65532:65532")
    places = ("/data/", "/sites/", "/routes/", "/edge/")
    check("the app has files in each volume", all(any(path.startswith(place) for path in everything) for place in places), str(everything))
    mine = readable_as("65531:65531")
    check("the group of edge can read its file and nothing else of the app", mine == ["/edge/edge.sqlite3"], str(mine))
    modes = in_volumes({"edge-file": "/edge", "edge-marks": "/marks", "edge-reports": "/reports"}, "65531:65531", "stat", "-c", "%n %a %u:%g", "/edge", "/marks", "/reports")
    # What a new volume gets from the image of the app (docs/EDGE.md).
    expected = ["/edge 750 65532:65531", "/marks 770 65531:65531", "/reports 770 65531:65531"]
    check("the directories between app and edge have their owners and modes", modes == expected, str(modes))
    check("edge runs as a user of its own", "65531" in users["edge"] and "65531" not in users["app"], str(users))


def text_read_once(name: str, bearer: dict[str, str]) -> None:
    """A text that can be read once, with the volume that `edge` writes to and `app` clears. The rules are tested in tests/serving."""
    word, host = "smoke " + secrets.token_hex(8), f"{name}.hosted.localhost"
    api = url(APP_HOST, f"/api/v1/sites/hosted.localhost/{name}")
    headers = {**bearer, "Content-Type": "application/json"}
    form = {"Origin": f"http://{host}:{HTTP_PORT}", "Content-Type": "application/x-www-form-urlencoded"}
    text = {"title": "", "pictures": False, "once": True, "files": [{"name": "note.txt", "language": None, "content": word}]}

    def view() -> Response:
        return request("POST", url(host, "/.stuffcloud/view"), body=b"read=once", headers=form)

    made = request("PUT", api, body=b'{"visibility": "internal"}', headers=headers)
    stored = request("PUT", f"{api}/text", body=json.dumps(text).encode(), headers=headers)
    check("a text that can be read once is stored", (made.status, stored.status) == (201, 201), f"{made.status} {stored.status} {stored.body[:200]}")
    for _again in range(2):
        asked = get(url(host))
        check("looking at it uses nothing up", asked.status == 200 and word not in asked.body, str(asked.status))
    first, second = view(), view()
    check("who confirms reads it", first.status == 200 and word in first.body, str(first.status))
    check("nobody reads it a second time", second.status == 410 and word not in second.body, str(second.status))
    deadline = time.monotonic() + 30
    while (left := marks_there()) != [] and time.monotonic() < deadline:
        time.sleep(1)
    check("the app takes the mark of edge away", left == [], str(left))
    known = request("GET", f"{api}/text", headers=headers)
    check("its owner sees that it was read", known.status == 200 and word not in known.body and '"read_at":"' in known.body.replace(" ", ""), str(known.status))
    check("its site can be deleted", request("DELETE", api, headers=headers).status == 200)


def reported_site(name: str) -> None:
    """A report, with the volume that `edge` writes to and `app` clears. The rules are tested in tests/serving."""
    host, note = f"{name}.hosted.localhost", "smoke " + secrets.token_hex(8)
    form = {"Origin": f"http://{host}:{HTTP_PORT}", "Content-Type": "application/x-www-form-urlencoded"}
    asked = get(url(host, "/.stuffcloud/report"))
    check("a site has a page to report it", asked.status == 200 and 'name="reason"' in asked.body, str(asked.status))
    body = urllib.parse.urlencode({"reason": "other", "note": note}).encode()
    sent = request("POST", url(host, "/.stuffcloud/report"), body=body, headers=form)
    check("a report is accepted", sent.status == 200, f"{sent.status} {sent.body[:200]}")
    deadline = time.monotonic() + 30
    while host not in (known := json.dumps(on_host("report", "list"))) and time.monotonic() < deadline:
        time.sleep(1)
    check("the moderators have it", host in known, known[:200])
    left = in_volumes({"edge-reports": "/reports"}, "65531:65531", "ls", "-A", "/reports")
    check("the app takes the file of edge away", left == [], str(left))


def in_volumes(volumes: dict[str, str], user: str, program: str, *arguments: str) -> list[str]:
    """The lines that `program` prints when it runs as `user` with these volumes, which it can only read."""
    mounts = [part for name, target in volumes.items() for part in ("--volume", f"stuffcloud-dev_{name}:{target}:ro")]
    done = subprocess.run(
        [
            "docker", "run", "--rm", "--network", "none", "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges:true",
            "--user", user, *mounts, "--entrypoint", program, "stuffcloud-dev-caddy:local", *arguments,
        ],
        check=False, capture_output=True, text=True, timeout=60,
    )
    return done.stdout.splitlines() if done.returncode == 0 else [f"error: {done.stderr}"]


def marks_there() -> list[str]:
    """What is in the volume that `edge` writes to."""
    return in_volumes({"edge-marks": "/marks"}, "65531:65531", "ls", "-A", "/marks")


def readable_as(user: str) -> list[str]:
    """The files in the volumes of the app that `user` could read with all of them. `edge` gets one volume only; its rights alone have
    to be enough too (#104)."""
    volumes = {"app-data": "/data", "site-files": "/sites", "site-routes": "/routes", "edge-file": "/edge"}
    look = 'find "$@" -type f 2>/dev/null | while read -r file; do if [ -r "$file" ]; then echo "$file"; fi; done'
    return sorted(in_volumes(volumes, user, "sh", "-c", look, "look", *volumes.values()))


def cookies() -> None:
    jar = http.cookiejar.CookieJar()
    opener = direct_opener(urllib.request.HTTPCookieProcessor(jar))
    reply = get(url(APP_HOST, "/__dev/set-cookie"), opener)
    check("app origin sets the probe cookie", reply.status == 200 and len(jar) == 1, str(reply.status))
    cookie = next(iter(jar), None)
    check("probe cookie is host-only (no Domain attribute)", cookie is not None and not cookie.domain_specified)
    on_app = get(url(APP_HOST, "/__dev/echo-cookie"), opener)
    check("probe cookie is sent to the app origin", "stuffcloud_dev_probe=app" in on_app.body, on_app.body)
    name = "s" + secrets.token_hex(6)
    on_site = get(url(f"{name}.{SITES_BASE}", "/__dev/echo-cookie"), opener)
    check("probe cookie is NOT sent to a site origin", on_site.status == 200 and "stuffcloud_dev_probe" not in on_site.body, on_site.body)


def tunnel_listener() -> None:
    public = tunnel(f"public.{SITES_BASE}")
    check("tunnel serves the public site", "200 OK" in public.split("\n", 1)[0] and "Public site" in public)
    unknown = tunnel("nonexistent.invalid")
    check("tunnel answers an unknown name with 404", "404" in unknown.split("\n", 1)[0])
    for label, host in (
        ("the app address", APP_HOST),
        ("an internal site", f"internal.{SITES_BASE}"),
        ("the site base itself", SITES_BASE),
        ("the mail UI", MAIL_HOST),
    ):
        check(f"tunnel treats {label} like an unknown name", tunnel(host) == unknown)
    api_status = tunnel(f"public.{SITES_BASE}", "/api/v1/openapi.json").split("\n", 1)[0]
    check("tunnel does not route the API", "200" not in api_status, api_status)
    helper_status = tunnel(f"public.{SITES_BASE}", "/__dev/echo-cookie").split("\n", 1)[0]
    check("tunnel does not offer dev helpers", "200" not in helper_status, helper_status)
    plain = in_connector("curl", "--silent", "--include", "--header", f"Host: public.{SITES_BASE}", "http://caddy:8090/")
    check("tunnel refuses plain HTTP", " 400 " in plain.stdout.split("\n", 1)[0] and "Public site" not in plain.stdout, plain.stdout[:200])
    stranger = in_connector("curl", "--silent", "--show-error", "--connect-to", "::caddy:8090", TUNNEL_ORIGIN)
    # 60: the certificate could not be verified.
    check("the certificate of the tunnel listener is unknown to everybody else", stranger.returncode == 60, stranger.stderr.strip())
    given = in_connector("ls", "-A", "/etc/connector", "/data/caddy").stdout.split()
    check("the connector has the root certificate and no key", given == ["/data/caddy:", "/etc/connector:", "root.crt"], str(given))


def mail() -> None:
    subject = "smoke " + secrets.token_hex(4)
    message = EmailMessage()
    message["From"], message["To"], message["Subject"] = "dev@example.com", "user@example.com", subject
    message.set_content("Dev stack smoke test.")
    with smtplib.SMTP("127.0.0.1", SMTP_PORT, timeout=15) as smtp:
        smtp.send_message(message)
    ui = get(url(MAIL_HOST))
    check("mail UI is served through Caddy", ui.status == 200 and "Mailpit" in ui.body, str(ui.status))
    listing = get(url(MAIL_HOST, "/api/v1/messages"))
    try:
        subjects = [m.get("Subject") for m in json.loads(listing.body).get("messages", [])]
    except (json.JSONDecodeError, AttributeError):
        subjects = []
    check("Mailpit stored the message sent over SMTP", subject in subjects, listing.body[:200])


def anonymous_csrf() -> str:
    """A CSRF token of the session endpoint (header and cookie of anonymous writes)."""
    session = get(url(APP_HOST, "/api/v1/auth/session"))
    try:
        return str(json.loads(session.body).get("csrf_token", ""))
    except json.JSONDecodeError:
        return ""


def login_from_host(token: str) -> Response:
    body = json.dumps({"login": "nobody" + secrets.token_hex(4), "password": "a wrong passphrase"}).encode()
    return request(
        "POST",
        url(APP_HOST, "/api/v1/auth/login"),
        body=body,
        headers={
            "Content-Type": "application/json",
            "Origin": f"http://{APP_HOST}:{HTTP_PORT}",
            "X-CSRF-Token": token,
            "Cookie": f"__Host-stuffcloud-csrf={token}",
        },
    )


def login_from_inside_caddy(token: str) -> str:
    """Status of a failed login sent from inside the Caddy container: another client address."""
    body = json.dumps({"login": "nobody" + secrets.token_hex(4), "password": "a wrong passphrase"})
    done = subprocess.run(
        ["docker", "compose", "-f", COMPOSE_FILE, "exec", "-T", "caddy",
         "curl", "--silent", "--output", "/dev/null", "--write-out", "%{http_code}",
         "--header", f"Host: {APP_HOST}:{HTTP_PORT}",
         "--header", f"Origin: http://{APP_HOST}:{HTTP_PORT}",
         "--header", f"X-CSRF-Token: {token}",
         "--header", f"Cookie: __Host-stuffcloud-csrf={token}",
         "--header", "Content-Type: application/json",
         "--data", body,
         "http://127.0.0.1:8080/api/v1/auth/login"],
        check=False, capture_output=True, text=True, timeout=60,
    )
    if done.returncode != 0:
        raise RuntimeError(f"docker compose exec failed: {done.stderr.strip()}")
    return done.stdout.strip()


def post_json(path: str, body: dict[str, object], token: str) -> Response:
    """A write from the app origin with the CSRF checks passed (header and cookie of the token)."""
    return request(
        "POST",
        url(APP_HOST, path),
        body=json.dumps(body).encode(),
        headers={
            "Content-Type": "application/json",
            "Origin": f"http://{APP_HOST}:{HTTP_PORT}",
            "X-CSRF-Token": token,
            "Cookie": f"__Host-stuffcloud-csrf={token}",
        },
    )


def mailbox_message(address: str, subject: str) -> dict[str, object] | None:
    """The newest Mailpit message to `address` with `subject`, with its text, or None."""
    listing = get(url(MAIL_HOST, "/api/v1/messages"))
    try:
        messages = json.loads(listing.body).get("messages", [])
    except (json.JSONDecodeError, AttributeError):
        return None
    for message in messages:
        recipients = [str(entry.get("Address", "")) for entry in message.get("To", [])]
        if address in recipients and message.get("Subject") == subject:
            detail = get(url(MAIL_HOST, f"/api/v1/message/{message['ID']}"))
            try:
                return {**message, **json.loads(detail.body)}
            except json.JSONDecodeError:
                return None
    return None


def reset_mail() -> None:
    features = get(url(APP_HOST, "/api/v1/features"))
    check("the dev bootstrap file sets mail up (features.mail)", features.status == 200 and json.loads(features.body).get("mail") is True, features.body[:200])
    suffix = secrets.token_hex(4)
    login, address = f"smoke{suffix}", f"smoke-{suffix}@example.com"
    token = anonymous_csrf()
    registered = post_json(
        "/api/v1/auth/register",
        {"login": login, "email": address, "password": "a long smoke passphrase"},
        token,
    )
    check("an account registers (the dev stack has open sign-up)", registered.status == 201, f"{registered.status} {registered.body[:200]}")
    asked = post_json("/api/v1/auth/password-reset/request", {"login": address, "language": "de"}, token)
    check("the request for a reset link is accepted", asked.status == 202 and asked.body == "", f"{asked.status} {asked.body[:200]}")
    unknown = post_json("/api/v1/auth/password-reset/request", {"login": f"nobody-{suffix}@example.com"}, token)
    check("an address nobody has gets the same answer", unknown.status == 202 and unknown.body == "", f"{unknown.status} {unknown.body[:200]}")
    subject = "stuffcloud: Passwort zurücksetzen"
    message = None
    for _ in range(40):
        message = mailbox_message(address, subject)
        if message is not None:
            break
        time.sleep(0.5)
    check("the reset mail arrives in Mailpit", message is not None, f"no message for {address}")
    if message is None:
        return
    sender = message.get("From", {})
    check(
        "the mail comes from the configured sender, in plain text",
        isinstance(sender, dict) and sender.get("Address") == "noreply@stuff.localhost" and not message.get("HTML"),
        json.dumps({"From": sender, "HTML": bool(message.get("HTML"))}),
    )
    text = str(message.get("Text", ""))
    found = re.search(r"/password-reset#token=([0-9a-f]{64})", text)
    check("the mail carries one reset link with a token", found is not None and text.count("#token=") == 1, text[:300])
    if found is None:
        return
    check("no other mail went to the unknown address", mailbox_message(f"nobody-{suffix}@example.com", subject) is None)
    redeemed = post_json("/api/v1/auth/password-reset", {"token": found.group(1), "password": "a different smoke passphrase"}, token)
    check("the link redeems and sets the new password", redeemed.status == 204, f"{redeemed.status} {redeemed.body[:200]}")
    logged_in = post_json("/api/v1/auth/login", {"login": login, "password": "a different smoke passphrase"}, token)
    check("the new password logs in", logged_in.status == 200, f"{logged_in.status} {logged_in.body[:200]}")


def forged_addresses() -> None:
    token = anonymous_csrf()
    # 20 failures are free per address and one more is checked, so the 22nd attempt waits when all of
    # them count for the container. BusyBox wget prints the status line; every login name is new.
    name = "forged" + secrets.token_hex(4)
    script = (
        "for n in $(seq 1 22); do wget -q -S -O /dev/null"
        ' --header "X-Forwarded-For: 203.0.113.$n"'
        f' --header "Origin: http://{APP_HOST}:{HTTP_PORT}"'
        f' --header "X-CSRF-Token: {token}"'
        f' --header "Cookie: __Host-stuffcloud-csrf={token}"'
        ' --header "Content-Type: application/json"'
        f' --post-data \'{{"login":"{name}\'"$n"\'","password":"a wrong passphrase"}}\''
        " http://app:8000/api/v1/auth/login 2>&1; done; true"
    )
    done = subprocess.run(
        ["docker", "compose", "-f", COMPOSE_FILE, "exec", "-T", "mailpit", "sh", "-c", script],
        check=False, capture_output=True, text=True, timeout=120,
    )
    if done.returncode != 0:
        raise RuntimeError(f"docker compose exec failed: {done.stderr.strip()}")
    # `-S` prints the status line indented; the error line of wget names it once more, not indented.
    statuses = re.findall(r"^\s+HTTP/1\.[01] (\d{3})", done.stdout, re.MULTILINE)
    check(
        "forged X-Forwarded-For values of another container count as one client",
        statuses == ["401"] * 21 + ["429"],
        f"{statuses} {done.stdout[:300]}",
    )


def throttles() -> None:
    token = anonymous_csrf()
    check("session endpoint hands out a CSRF token for the logins", len(token) == 64)
    # 20 failures are free per address; the next ones wait 1, 2, 4, 8 seconds. Walk up to a wait
    # of at least 8 seconds, long enough for the check from the other client below.
    statuses: list[int] = []
    wait = 0
    for _ in range(40):
        reply = login_from_host(token)
        statuses.append(reply.status)
        if reply.status == 429:
            wait = int(reply.headers.get("retry-after", "0"))
            if wait >= 8:
                break
            time.sleep(wait)
        elif reply.status != 401:
            break
    check(
        "failed logins from the host are throttled after the free ones",
        statuses[:21] == [401] * 21 and statuses[-1] == 429 and wait >= 8,
        f"{statuses} retry-after {wait}",
    )
    started = time.monotonic()
    inside = login_from_inside_caddy(token)
    check(
        "another client behind Caddy is still checked while the host waits (per-client buckets)",
        inside == "401",
        inside,
    )
    still = login_from_host(token)
    check(
        "the host is still throttled after that check",
        still.status == 429 and time.monotonic() - started < wait,
        f"{still.status} after {time.monotonic() - started:.1f}s of {wait}s",
    )


def main() -> int:
    for section in (web_app, api, sites, hosted_site, cookies, tunnel_listener, mail, reset_mail, forged_addresses, throttles):
        print(f"-- {section.__name__}")
        try:
            section()
        except (OSError, RuntimeError, subprocess.SubprocessError) as err:
            check(f"{section.__name__} ran", False, repr(err))
    if FAILURES:
        print(f"\n{len(FAILURES)} check(s) failed:")
        for name in FAILURES:
            print(f"::error::dev stack smoke test: {name}")
        return 1
    print("\nAll checks passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
