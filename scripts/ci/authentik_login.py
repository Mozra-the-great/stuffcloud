#!/usr/bin/env python3
"""The login through an OpenID provider against a real authentik (compose.authentik.yml, #36), stdlib only.

    python3 scripts/ci/authentik_login.py prepare
    docker compose -f compose.authentik.yml up --build --wait
    python3 scripts/ci/authentik_login.py check
    docker compose -f compose.authentik.yml down --volumes

`prepare` makes the secrets and the certificate of one run in `secrets/authentik` (git-ignored; needs `openssl`).
`check` sets authentik up from the blueprints in `docker/authentik/blueprints` and plays the browser of three
people: it follows every redirect and answers the login form of authentik over the interface its own pages use.
It needs a stack that was just started. What it proves:

- a whole login with PKCE, client secret, state and nonce, and that the set-up in `docs/OIDC.md` is enough
- the first login of somebody whose name is taken here: they choose one, and the next login finds the account
- a group gives a role; whoever leaves it loses the role at the next login, and a rename changes nothing
- a step-up asks for the password again, also the second time in the same session of authentik
- linking an account asks for the password again although somebody is logged in at authentik, and names whose
  account was linked (#479)
- a client secret that was changed at the provider is a 503 with the cause in the log, not a wrong password
- without a signing key authentik signs with HS256, which is refused
- the local admin logs in with a password while authentik is stopped

No secret is printed or given on a command line. Exit code 0 when every check passed, 1 otherwise.
"""
from __future__ import annotations

import http.cookiejar
import json
import os
import pathlib
import re
import secrets
import shutil
import socket
import ssl
import subprocess
import sys
import time
import urllib.error
import urllib.request
from collections.abc import Callable
from typing import Any
from urllib.parse import parse_qsl, urlencode, urljoin, urlsplit

REPO = pathlib.Path(__file__).resolve().parents[2]
RUN = REPO / "secrets" / "authentik"
COMPOSE = ["docker", "compose", "-f", str(REPO / "compose.authentik.yml")]

APP = "https://app.example.test:8443"
PROVIDER = "https://id.example.test:8443"
ISSUER = f"{PROVIDER}/application/o/stuffcloud/"
CALLBACK = f"{APP}/login/oidc"

SECRETS = (
    "postgres_password",
    "authentik_secret_key",
    "client_secret",
    "changed_client_secret",
    "person_password",
    "admin_password",
)
# The app takes a login up to a minute before the question as a new one (its clock tolerance).
CLOCK_TOLERANCE_SECONDS = 60
READY_SECONDS = 300

FAILURES: list[str] = []


class StepError(Exception):
    """A step did not get the answer that the next one needs."""


def check(name: str, ok: bool, detail: str = "") -> None:
    print(f"{'ok  ' if ok else 'FAIL'} {name}" + (f" ({detail})" if detail and not ok else ""), flush=True)
    if not ok:
        FAILURES.append(name)


def secret(name: str) -> str:
    return (RUN / name).read_text(encoding="ascii").strip()


# ── prepare ───────────────────────────────────────────────────────────────────────────────


def openssl(*args: str) -> None:
    subprocess.run(["openssl", *args], check=True, cwd=RUN, capture_output=True, timeout=60)


def prepare() -> int:
    if RUN.exists():
        shutil.rmtree(RUN)
    # The containers read the files as other users, so the directory is what keeps them private.
    RUN.mkdir(parents=True, mode=0o700)
    for name in SECRETS:
        (RUN / name).write_text(secrets.token_hex(32), encoding="ascii")
    openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "2",
            "-subj", "/CN=stuffcloud test authority", "-keyout", "tls_authority_private", "-out", "tls_authority",
            "-addext", "keyUsage=critical,keyCertSign")
    openssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-subj", "/CN=example.test",
            "-keyout", "tls_private", "-out", "tls_request")
    (RUN / "tls_extensions").write_text(
        "subjectAltName=DNS:app.example.test,DNS:id.example.test\n"
        "basicConstraints=critical,CA:FALSE\nextendedKeyUsage=serverAuth\n"
        "subjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid\n",
        encoding="ascii",
    )
    openssl("x509", "-req", "-in", "tls_request", "-CA", "tls_authority", "-CAkey", "tls_authority_private",
            "-days", "2", "-extfile", "tls_extensions", "-out", "tls_certificate")
    (RUN / "tls_authority_private").unlink()
    for path in RUN.iterdir():
        path.chmod(0o644)
    print("The secrets and the certificate of this run are in secrets/authentik.")
    return 0


# ── the stack ─────────────────────────────────────────────────────────────────────────────


def compose(*args: str, timeout: int = 180) -> subprocess.CompletedProcess[str]:
    return subprocess.run([*COMPOSE, *args], check=False, capture_output=True, text=True, timeout=timeout)


def blueprints(*names: str) -> bool:
    """Applies blueprints inside authentik; whether they were taken."""
    paths = [f"stuffcloud/{name}.yaml" for name in names]
    done = compose("exec", "-T", "worker", "ak", "apply_blueprint", *paths)
    if done.returncode != 0:
        # The messages name fields and our own file names; the values of the run are not in them.
        print("\n".join(line for line in done.stderr.splitlines()[-12:] if not has_secret(line)), flush=True)
    return done.returncode == 0


def change(*names: str) -> None:
    if not blueprints(*names):
        raise StepError(f"authentik did not take {', '.join(names)}")


def app_log() -> str:
    done = compose("logs", "--no-color", "--no-log-prefix", "app")
    return done.stdout + done.stderr


def has_secret(text: str) -> bool:
    return any(secret(name) in text for name in SECRETS)


def reasons() -> list[str]:
    """Every reason the app logged so far."""
    found: list[str] = []
    for line in app_log().splitlines():
        try:
            entry = json.loads(line)
        except json.JSONDecodeError:
            continue
        reason = entry.get("reason") or (entry.get("fields") or {}).get("reason")
        if isinstance(reason, str):
            found.append(reason)
    return found


# ── the browser ───────────────────────────────────────────────────────────────────────────


def to_loopback() -> None:
    """Every name is this machine: no DNS or hosts entry is needed, and no request can leave it."""
    real: Callable[..., Any] = socket.getaddrinfo

    def resolve(_host: object, *args: object, **kwargs: object) -> object:
        return real("127.0.0.1", *args, **kwargs)

    socket.getaddrinfo = resolve  # type: ignore[assignment]


class Reply:
    def __init__(self, status: int, headers: dict[str, str], body: str) -> None:
        self.status, self.headers, self.body = status, headers, body

    def json(self) -> dict[str, Any]:
        try:
            document = json.loads(self.body)
        except json.JSONDecodeError:
            return {}
        return document if isinstance(document, dict) else {}

    def problem(self) -> str:
        return str(self.json().get("type", "")).rpartition("#")[2]


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_args: object, **_kwargs: object) -> None:
        return None


class Browser:
    """The cookies of one person, at the app and at authentik."""

    def __init__(self) -> None:
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({}),
            urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(RUN / "tls_authority"))),
            urllib.request.HTTPCookieProcessor(self.jar),
            NoRedirect(),
        )
        # How often authentik asked for the password.
        self.asked = 0

    def send(self, method: str, url: str, body: dict[str, Any] | None = None, headers: dict[str, str] | None = None) -> Reply:
        data = None if body is None else json.dumps(body).encode()
        kind = {} if body is None else {"Content-Type": "application/json"}
        request = urllib.request.Request(url, data=data, method=method, headers={**kind, **(headers or {})})
        try:
            with self.opener.open(request, timeout=60) as reply:
                return Reply(reply.status, {k.lower(): v for k, v in reply.headers.items()}, reply.read().decode("utf-8", "replace"))
        except urllib.error.HTTPError as error:
            return Reply(error.code, {k.lower(): v for k, v in error.headers.items()}, error.read().decode("utf-8", "replace"))

    # At the app.

    def session(self) -> dict[str, Any]:
        return self.send("GET", f"{APP}/api/v1/auth/session").json()

    def write(self, path: str, body: dict[str, Any] | None = None) -> Reply:
        headers = {"Origin": APP, "X-CSRF-Token": str(self.session().get("csrf_token", ""))}
        return self.send("POST", f"{APP}{path}", body, headers)

    def user(self) -> dict[str, Any]:
        user = self.session().get("user")
        return user if isinstance(user, dict) else {}

    def begin(self, path: str) -> str:
        reply = self.write(path)
        address = reply.json().get("authorization_url")
        if reply.status != 200 or not isinstance(address, str):
            raise StepError(f"{path} answers {reply.status} {reply.problem()}")
        return address

    # At authentik.

    def at_provider(self, address: str, name: str) -> dict[str, Any]:
        """Goes to the provider and logs in when it asks; what the page /login/oidc gets."""
        for _hop in range(20):
            if address.startswith(f"{CALLBACK}?"):
                given = dict(parse_qsl(urlsplit(address).query))
                if "code" not in given:
                    raise StepError(f"authentik answers {given.get('error', 'nothing')}")
                return {key: given[key] for key in ("state", "code", "iss") if key in given}
            if not address.startswith(f"{PROVIDER}/"):
                raise StepError("authentik leads to another address")
            reply = self.send("GET", address)
            page = urlsplit(address)
            flow = re.fullmatch(r"/if/flow/([\w-]+)/", page.path)
            if reply.status in (301, 302, 303, 307):
                address = urljoin(address, reply.headers.get("location", ""))
            elif reply.status == 200 and flow is not None:
                address = self.flow(flow.group(1), page.query, name)
            else:
                raise StepError(f"authentik answers {reply.status} at {page.path}")
        raise StepError("authentik leads in circles")

    def flow(self, slug: str, query: str, name: str) -> str:
        """Answers the forms of one flow; where it leads."""
        address = f"{PROVIDER}/api/v3/flows/executor/{slug}/?{urlencode({'query': query})}"
        reply = self.send("GET", address, headers={"Accept": "application/json"})
        for _stage in range(12):
            if reply.status in (301, 302, 303):
                reply = self.send("GET", urljoin(address, reply.headers.get("location", "")), headers={"Accept": "application/json"})
                continue
            challenge = reply.json()
            component = challenge.get("component")
            if component == "xak-flow-redirect":
                return urljoin(f"{PROVIDER}/", str(challenge.get("to", "")))
            answer: dict[str, Any] = {"component": component}
            if component == "ak-stage-identification":
                answer["uid_field"] = name
            elif component != "ak-stage-password":
                raise StepError(f"authentik shows {component} ({reply.status}) in {slug}")
            if component == "ak-stage-password" or challenge.get("password_fields"):
                answer["password"] = secret("person_password")
                self.asked += 1
            if challenge.get("response_errors"):
                raise StepError(f"authentik refuses the answer to {component}")
            headers = {"Accept": "application/json", "Origin": PROVIDER, "Referer": f"{PROVIDER}/if/flow/{slug}/"}
            for cookie in self.jar:
                if cookie.name == "authentik_csrf":
                    headers["X-authentik-CSRF"] = str(cookie.value)
            reply = self.send("POST", address, answer, headers)
        raise StepError(f"{slug} does not end")

    def log_in(self, name: str) -> Reply:
        """The whole login through authentik as `name`."""
        answer = self.at_provider(self.begin("/api/v1/auth/oidc/options"), name)
        return self.write("/api/v1/auth/oidc", answer)

    def step_up(self, name: str) -> Reply:
        answer = self.at_provider(self.begin("/api/v1/auth/step-up/oidc/options"), name)
        return self.write("/api/v1/auth/step-up/oidc", answer)


def password_login(browser: Browser | None = None) -> Reply:
    body = {"login": "root", "password": secret("admin_password")}
    return (browser or Browser()).write("/api/v1/auth/login", body)


def summary(reply: Reply) -> str:
    return f"{reply.status} {reply.problem()}"


# ── the checks ────────────────────────────────────────────────────────────────────────────


def provider_as_in_the_guide() -> None:
    # authentik makes its flows, scopes and certificate in the background after the first start.
    until = time.monotonic() + READY_SECONDS
    discovery: dict[str, Any] = {}
    while time.monotonic() < until:
        if blueprints("people", "provider"):
            discovery = Browser().send("GET", f"{ISSUER}.well-known/openid-configuration").json()
            if discovery.get("id_token_signing_alg_values_supported") == ["RS256"]:
                break
        time.sleep(5)
    check("the issuer is the address of the guide", discovery.get("issuer") == ISSUER, str(discovery.get("issuer")))
    check("its own certificate signs with RS256", discovery.get("id_token_signing_alg_values_supported") == ["RS256"])
    endpoints = [str(discovery.get(name, "")) for name in ("authorization_endpoint", "token_endpoint", "jwks_uri")]
    check("every endpoint is on the origin of the issuer", all(e.startswith(f"{PROVIDER}/") for e in endpoints), str(endpoints))
    check("the scope `profile` brings the groups", "groups" in discovery.get("claims_supported", []))

    features = Browser().send("GET", f"{APP}/api/v1/features").json()
    check("the login page gets the name of the button", "Login of the example" in json.dumps(features), json.dumps(features))

    address = Browser().begin("/api/v1/auth/oidc/options")
    wrong = address.replace(urlencode({"u": CALLBACK})[2:], urlencode({"u": f"{CALLBACK}/other"})[2:])
    reply = Browser().send("GET", wrong)
    check("another redirect URI is refused", wrong != address and reply.status == 400, str(reply.status))


def first_login_with_a_taken_name() -> Browser:
    robin = Browser()
    asked = robin.log_in("root")
    check("the name of the local admin is taken", asked.status == 202 and asked.json().get("taken") == "root", summary(asked))
    check("nobody is logged in yet", robin.user() == {})
    chosen = robin.write("/api/v1/auth/oidc/account", {"ticket": asked.json().get("ticket"), "login": "robin"})
    check("a name is chosen and the account is there", chosen.status == 200, summary(chosen))
    check("it is no admin", robin.user() == {"login": "robin", "role": "user", "kind": "person"}, str(robin.user()))

    again = Browser()
    reply = again.log_in("root")
    check("the second login finds the account", reply.status == 200 and again.user().get("login") == "robin", summary(reply))
    listed = compose("exec", "-T", "app", "/usr/local/bin/stuffcloud-app", "identity", "list", "robin").stdout
    check("the account has one link", listed.count(ISSUER) == 1)
    return again


def roles() -> None:
    alice = Browser()
    reply = alice.log_in("alice")
    check("the group makes an admin", reply.status == 200 and alice.user().get("role") == "admin", f"{summary(reply)} {alice.user()}")
    account = alice.send("GET", f"{APP}/api/v1/account").json()
    check("the address is not kept, because authentik does not vouch for it", account.get("login") == "alice" and account.get("email") is None)

    change("alice-changed")
    check("until the next login the role stays", alice.user().get("role") == "admin", str(alice.user()))
    renamed = Browser()
    reply = renamed.log_in("alicia")
    check("the same account after a rename", reply.status == 200 and renamed.user().get("login") == "alice", summary(reply))
    check("without the group the role is gone", renamed.user().get("role") == "user", str(renamed.user()))
    check("the session of the admin has ended", alice.user() == {}, str(alice.user()))


def step_up(browser: Browser, name: str) -> float:
    """A step-up of a session through authentik; when the password was given."""
    # The provider and the session say when in whole seconds: the new time has to be another one.
    time.sleep(2)
    asked, before = browser.asked, browser.session().get("session", {}).get("step_up_expires_at", "")
    reply = browser.step_up("root")
    given = time.monotonic()
    check(f"{name}: authentik asks for the password again", browser.asked == asked + 1, f"asked {browser.asked - asked} times")
    after = browser.session().get("session", {}).get("step_up_expires_at", "")
    check(f"{name}: the session is confirmed", reply.status == 200 and after > before, summary(reply))
    return given


def link() -> None:
    browser = Browser()
    # Somebody has a session at authentik in this browser. The answer is not used, so nobody is logged in here.
    browser.at_provider(browser.begin("/api/v1/auth/oidc/options"), "carol")
    check("only authentik has a session", browser.asked == 1 and browser.user() == {}, f"asked {browser.asked} times")
    login = password_login(browser)
    check("the local admin logs in in the same browser", login.status == 200, summary(login))
    answer = browser.at_provider(browser.begin("/api/v1/account/identities/options"), "carol")
    check("linking: authentik asks for the password again", browser.asked == 2, f"asked {browser.asked - 1} times")
    reply = browser.write("/api/v1/account/identities", answer)
    check("the account is linked", reply.status == 201, summary(reply))
    check("the answer says whose account it was", reply.json().get("account_name") == "carol", str(reply.json().get("account_name")))


def changed_client_secret() -> None:
    change("secret-changed")
    reply = Browser().log_in("root")
    check("a changed client secret: the provider cannot be used", (reply.status, reply.problem()) == (503, "provider-unavailable"), summary(reply))
    check("the log says why", "invalid_client" in reasons(), str(reasons()))
    check("the local admin logs in with a password", password_login().status == 200)
    change("provider")
    check("with the right secret the login works again", Browser().log_in("root").status == 200)


def no_signing_key() -> None:
    change("no-signing-key")
    reply = Browser().log_in("root")
    check("a token signed with the client secret is refused", (reply.status, reply.problem()) == (401, "invalid-credentials"), summary(reply))
    check("the log names the algorithm", "algorithm" in reasons(), str(reasons()))


def provider_is_down() -> None:
    browser = Browser()
    address = browser.begin("/api/v1/auth/oidc/options")
    if compose("stop", "authentik").returncode != 0:
        raise StepError("authentik does not stop")
    state = dict(parse_qsl(urlsplit(address).query)).get("state")
    reply = browser.write("/api/v1/auth/oidc", {"state": state, "code": "0" * 32})
    check("authentik is stopped: 503", (reply.status, reply.problem()) == (503, "provider-unavailable"), summary(reply))
    login = password_login()
    user = login.json().get("user", {})
    check("the local admin still logs in", login.status == 200 and user.get("role") == "admin", summary(login))


def run_checks() -> None:
    provider_as_in_the_guide()
    robin = first_login_with_a_taken_name()
    given = step_up(robin, "step-up")
    roles()
    link()
    changed_client_secret()
    # Longer than the clock tolerance: only then a login that authentik did not ask for is noticed.
    time.sleep(max(0.0, given + CLOCK_TOLERANCE_SECONDS + 5 - time.monotonic()))
    _given = step_up(robin, "second step-up")
    no_signing_key()
    provider_is_down()
    check("no secret of the run is in the log of the app", not has_secret(app_log()))


def main(argv: list[str]) -> int:
    if argv == ["prepare"]:
        return prepare()
    if argv != ["check"]:
        print("usage: authentik_login.py prepare|check", file=sys.stderr)
        return 2
    to_loopback()
    try:
        run_checks()
    except (OSError, StepError, subprocess.SubprocessError) as error:
        # A failed command would print its arguments, which hold no secret.
        check("every step ran", False, f"{type(error).__name__}: {error}")
    if FAILURES:
        print(f"\n{len(FAILURES)} check(s) failed:")
        for name in FAILURES:
            print(f"::error::login through authentik: {name}")
        return 1
    print("\nAll checks passed.")
    return 0


if __name__ == "__main__":
    os.umask(0o022)
    sys.exit(main(sys.argv[1:]))
