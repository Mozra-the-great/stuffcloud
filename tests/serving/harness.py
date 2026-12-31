"""A real Caddy with docker/caddy/serving.caddy, made-up sites and stubs for `edge` and `app` (H-03, ADR 0049).

Standard library only. `STUFFCLOUD_CADDY` is the program (default: `caddy`), or `STUFFCLOUD_CADDY_IMAGE` a container
image that has it (CI: the image of the dev stack, so the version is the pinned one).
"""
from __future__ import annotations

import functools
import http.client
import http.server
import json
import os
import pathlib
import random
import re
import shutil
import socket
import ssl
import subprocess
import tempfile
import threading
import time
from collections.abc import Iterator, Mapping, Sequence
from dataclasses import dataclass, field
from typing import Any

REPO = pathlib.Path(__file__).resolve().parents[2]
SERVING = REPO / "docker/caddy/serving.caddy"
DOCUMENT = (REPO / "docs/security/hosting.md").read_text(encoding="utf-8")

BASE = "example.org"
APP_HOST = "stuff.example.org"
APP_ORIGIN = f"https://{APP_HOST}"
# The address of the tunnel connector in these tests: the one peer whose word about the client counts.
CONNECTOR = "127.0.0.2"
# Another proxy in front of the LAN listener, which the operator entered in `trusted_proxies`.
OUTER_PROXY = "127.0.0.3"
# The same, and the operator forgot `STUFFCLOUD_TRUSTED_PROXIES`.
HALF_ENTERED_PROXY = "127.0.0.4"
# The name in the certificate of the tunnel listener (ADR 0051).
TUNNEL_NAME = "tunnel.stuffcloud.internal"

# docs/security/hosting.md, section 6: "every other response header must be on the short list of neutral ones".
NEUTRAL = {
    "content-type", "content-length", "date", "etag", "last-modified", "accept-ranges", "content-range",
    "content-encoding", "vary", "location", "retry-after", "allow", "content-disposition", "alt-svc",
}


# ── The document ──────────────────────────────────────────────────────────────────────────


def _block(info: str) -> dict[str, str]:
    parts = DOCUMENT.split(f"\n```{info}\n")
    if len(parts) != 2:
        raise AssertionError(f"docs/security/hosting.md must have exactly one block {info!r}")
    lines = parts[1].split("\n```")[0].splitlines()
    return {name.lower(): value for name, value in (line.split(": ", 1) for line in lines)}


def header_set(name: str, listener: str = "lan", protected: bool = False) -> dict[str, str]:
    """The header set `name` as a listener has to send it, names in lower case."""
    found = _block(f"http headers:{name}")
    if protected:
        found |= _block("http override:protected")
    ancestors = f"'self' {APP_ORIGIN}" if listener == "lan" else "'self'"
    return {key: value.replace("{frame_ancestors}", ancestors) for key, value in found.items()}


@dataclass(frozen=True)
class Row:
    """A row of the content-type table."""

    extensions: tuple[str, ...]
    content_type: str
    anonymous: str
    account: str


def content_types() -> list[Row]:
    table = DOCUMENT.split("<!-- content-types:start -->")[1].split("<!-- content-types:end -->")[0]
    rows = []
    for line in table.splitlines():
        if line.startswith("| `"):
            cells = [cell.strip() for cell in line.split("|")]
            rows.append(Row(tuple(cells[1].strip("`").split()), cells[2].strip("`"), cells[3], cells[4]))
    return rows


# ── Requests ──────────────────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Answer:
    status: int
    headers: tuple[tuple[str, str], ...]
    body: bytes

    def get(self, name: str) -> str | None:
        values = [value for key, value in self.headers if key.lower() == name.lower()]
        return ", ".join(values) if values else None

    def policy(self) -> dict[str, str]:
        """Every header that is not neutral, names in lower case. A repeated one would show as joined."""
        names = {key.lower() for key, _ in self.headers} - NEUTRAL
        return {name: self.get(name) or "" for name in names}

    def comparable(self) -> tuple[object, ...]:
        """Everything but the date."""
        return self.status, tuple(pair for pair in self.headers if pair[0].lower() != "date"), self.body


@functools.lru_cache
def trusting(certificate: str) -> ssl.SSLContext:
    """Checks like a client that knows this authority only. Kept, because making one takes longer than a request."""
    context = ssl.create_default_context(cadata=certificate)
    context.minimum_version = ssl.TLSVersion.TLSv1_2
    return context


@dataclass(frozen=True)
class Listener:
    port: int
    # The certificate authority of the tunnel listener, the one that the connector trusts. Without one: plain HTTP.
    root: pathlib.Path | None = None

    def connect(self, source: str = "127.0.0.1", name: str = TUNNEL_NAME) -> socket.socket:
        connection = socket.create_connection(("127.0.0.1", self.port), timeout=10, source_address=(source, 0))
        if self.root is None:
            return connection
        # Otherwise the request waits 40 ms for the server to confirm the end of the handshake.
        connection.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        try:
            return trusting(self.root.read_text(encoding="ascii")).wrap_socket(connection, server_hostname=name)
        except BaseException:
            connection.close()
            raise


def ask(
    listener: Listener, host: str, target: str = "/", method: str = "GET", headers: Mapping[str, str] | Sequence[tuple[str, str]] | None = None,
    body: bytes = b"", source: str = "127.0.0.1",
) -> Answer:
    """One request, sent exactly as given: no library cleans the target or the host. Pairs of headers can have a name more than once."""
    lines = [f"{method} {target} HTTP/1.1", f"Host: {host}"]
    pairs = headers.items() if isinstance(headers, Mapping) else headers or ()
    lines += [f"{name}: {value}" for name, value in pairs]
    if body:
        lines.append(f"Content-Length: {len(body)}")
    with listener.connect(source) as connection:
        connection.sendall("\r\n".join(lines).encode("utf-8") + b"\r\n\r\n" + body)
        reply = http.client.HTTPResponse(connection, method=method)
        reply.begin()
        return Answer(reply.status, tuple(reply.getheaders()), reply.read())


# ── Stubs ─────────────────────────────────────────────────────────────────────────────────


@dataclass(frozen=True)
class Received:
    method: str
    target: str
    headers: tuple[tuple[str, str], ...]
    body: bytes

    def get(self, name: str) -> str | None:
        values = [value for key, value in self.headers if key.lower() == name.lower()]
        return ", ".join(values) if values else None


class Stub:
    """An HTTP server that keeps what it got. `edge` lets a visitor with the cookie `PASS` in."""

    PASS = "__Host-stuffcloud-site=right"

    def __init__(self, kind: str) -> None:
        self.received: list[Received] = []
        # Requests whose head is here, their body maybe not yet.
        self.begun = 0
        # What `edge` answers the form of a text that can be read once: the status, and the text it names.
        self.view: tuple[int, dict[str, str]] = (410, {})
        stub = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def _answer(self) -> None:
                stub.begun += 1
                body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
                stub.received.append(Received(self.command, self.path, tuple(self.headers.items()), body))
                status, headers, text = stub.edge(self.path, self.headers) if kind == "edge" else stub.app()
                self.send_response(status)
                for name, value in headers.items():
                    self.send_header(name, value)
                self.send_header("Content-Length", str(len(text)))
                self.end_headers()
                if self.command != "HEAD":
                    self.wfile.write(text)

            do_GET = do_POST = do_HEAD = do_PUT = do_DELETE = do_OPTIONS = do_PATCH = _answer  # noqa: N815

            def log_message(self, format: str, *args: object) -> None:  # noqa: A002
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def edge(self, target: str, headers: Mapping[str, str]) -> tuple[int, dict[str, str], bytes]:
        page = {**header_set("page-form"), "Content-Type": "text/html; charset=utf-8", "Via": "stub"}
        if target == "/authorize":
            if headers.get("Cookie") == self.PASS:
                return 204, {"X-Stub": "must not reach the visitor"}, b""
            return 401, page, b"<title>password</title>"
        if target == "/.stuffcloud/unlock":
            return 303, {**page, "Location": "/", "Set-Cookie": f"{self.PASS}; Path=/; Secure; HttpOnly"}, b""
        if target.partition("?")[0] == "/.stuffcloud/view":
            status, more = self.view
            return status, {**page, **more}, b"<title>edge</title>"
        return 200, page, b"<title>form</title>"

    def app(self) -> tuple[int, dict[str, str], bytes]:
        return 200, {"Content-Type": "application/json", "Content-Security-Policy": "default-src 'none'"}, b"{}"

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


# ── Caddy ─────────────────────────────────────────────────────────────────────────────────


def free_ports(count: int) -> list[int]:
    """Different free ports below the range from which Linux takes ports itself, so nothing else gets one meanwhile."""
    found: list[int] = []
    for port in random.sample(range(20_000, 32_000), 1_000):
        with socket.socket() as probe:
            try:
                probe.bind(("127.0.0.1", port))
            except OSError:
                continue
        found.append(port)
        if len(found) == count:
            return found
    raise AssertionError("no free ports")


def caddy(arguments: list[str], mounts: list[str], environment: Mapping[str, str] | None = None) -> list[str]:
    """The command that runs Caddy; `mounts` and `environment` are for the container, if it runs in one."""
    image = os.environ.get("STUFFCLOUD_CADDY_IMAGE")
    if image is None:
        return [os.environ.get("STUFFCLOUD_CADDY", "caddy"), *arguments]
    options = [part for mount in mounts for part in ("--volume", mount)]
    options += [part for name, value in (environment or {}).items() for part in ("--env", f"{name}={value}")]
    return [
        "docker", "run", "--rm", "--network", "host", "--user", f"{os.getuid()}:{os.getgid()}", "--read-only", "--cap-drop", "ALL",
        "--security-opt", "no-new-privileges:true", *options, "--entrypoint", "caddy", image, *arguments,
    ]


def adapted(config: pathlib.Path, environment: Mapping[str, str]) -> dict[str, Any]:
    """What Caddy makes of a Caddyfile, with the files beside it."""
    arguments = ["adapt", "--adapter", "caddyfile", "--config", str(config)]
    command = caddy(arguments, [f"{config.parent}:{config.parent}:ro"], environment)
    done = subprocess.run(command, env={**os.environ, **environment}, capture_output=True, check=False, timeout=60)
    if done.returncode != 0:
        raise AssertionError(done.stderr.decode("utf-8", "replace"))
    made: dict[str, Any] = json.loads(done.stdout)
    return made


@dataclass
class Stack:
    """Caddy, its stubs and its files. `site` and `file` add to them while it runs."""

    base: str = BASE
    app_host: str = APP_HOST
    # The LAN listener and `visitors` over TLS, as browsers need it (browser_stack.py). The tunnel listener always is.
    tls: bool = False
    # The port of the real app (hosting.py). Without one the app is a stub.
    app_port: int | None = None
    # The ports of the real `edge`, LAN and tunnel (test_edge.py). Without them both are stubs.
    edge_ports: tuple[int, int] | None = None
    root: pathlib.Path = field(default_factory=lambda: pathlib.Path(tempfile.mkdtemp(prefix="stuffcloud-serving-")))

    def __post_init__(self) -> None:
        self.files, self.routes, self.web = (self.root / name for name in ("files", "routes", "web"))
        for directory in (self.files, self.routes / self.base, self.web / "assets", self.root / "data"):
            directory.mkdir(parents=True)
        self.edge_lan, self.edge_tunnel, self.app = Stub("edge"), Stub("edge"), Stub("app")
        self.to_edge = self.edge_ports or (self.edge_lan.port, self.edge_tunnel.port)
        # Nobody listens at `dead`: `edge` that is not running.
        ports = free_ports(6)
        self.dead = ports.pop()
        self.authorities = self.root / "data/pki/authorities"
        # Where the tunnel provider would be: a connector in front of the tunnel listener, as a client written in Go like the
        # real one, and one that trusts another authority.
        self.lan, self.lan_without_edge, self.visitors, self.stranger = (Listener(port) for port in ports[:4])
        self.tunnel = Listener(ports[4], self.authorities / "stuffcloud-tunnel/root.crt")
        self.config = self.root / "Caddyfile"
        self.config.write_text(self._caddyfile(), encoding="utf-8", newline="\n")
        self.log = (self.root / "caddy.log").open("wb")
        self.start()

    def start(self) -> None:
        self.process = subprocess.Popen(self._command(self.config), stdout=self.log, stderr=subprocess.STDOUT)
        self._wait()

    def stop(self) -> None:
        self.process.terminate()
        self.process.wait(timeout=30)

    def _caddyfile(self) -> str:
        # For its certificates a listener has to be told the names.
        scheme, sites = ("https", f"*.{self.base}") if self.tls else ("http", "")
        origin = f"https://{self.app_host}:{self.lan.port}" if self.tls else f"https://{self.app_host}"
        certificates = "tls internal" if self.tls else ""
        tunnel = f"import stuffcloud_sites_tunnel {self.files} {self.routes} 127.0.0.1:{self.to_edge[1]}"
        connectors = "".join(
            f"""
{scheme}://{sites}:{listener.port} {{
	{certificates}
	header {{
		-Server
		-Via
		defer
	}}
	reverse_proxy https://127.0.0.1:{self.tunnel.port} {{
		header_up Host {{host}}
		transport http {{
			tls_server_name {TUNNEL_NAME}
			tls_trust_pool pki_root {authority}
		}}
	}}
}}
"""
            for listener, authority in ((self.visitors, "stuffcloud-tunnel"), (self.stranger, "local"))
        )
        return f"""
{{
	admin off
	auto_https disable_redirects
	skip_install_trust
	storage file_system {self.root / "data"}
	persist_config off
	default_bind 127.0.0.1
	servers 127.0.0.1:{self.tunnel.port} {{
		protocols h1 h2
		trusted_proxies static {CONNECTOR}/32
		client_ip_headers Cf-Connecting-Ip
		timeouts {{
			read_body 10s
		}}
	}}
	servers 127.0.0.1:{self.lan.port} {{
		trusted_proxies static {OUTER_PROXY}/32 {HALF_ENTERED_PROXY}/32
	}}
}}
import {SERVING}
{scheme}://{self.app_host}:{self.lan.port} {{
	{certificates}
	import stuffcloud_app {self.web} 127.0.0.1:{self.app_port or self.app.port}
}}
{scheme}://{sites}:{self.lan.port} {{
	{certificates}
	import stuffcloud_sites_lan {self.files} {self.routes} 127.0.0.1:{self.to_edge[0]} {origin}
}}
{scheme}://{sites}:{self.lan_without_edge.port} {{
	{certificates}
	import stuffcloud_sites_lan {self.files} {self.routes} 127.0.0.1:{self.dead} {origin}
}}
https://{TUNNEL_NAME}:{self.tunnel.port} {{
	import stuffcloud_tunnel_tls
	{tunnel}
}}
https://:{self.tunnel.port} {{
	import stuffcloud_tunnel_tls_other
	{tunnel}
}}
{connectors}"""

    def _command(self, config: pathlib.Path) -> list[str]:
        data = self.root / "data"
        mounts = [f"{self.root}:{self.root}:ro", f"{data}:{data}", f"{SERVING}:{SERVING}:ro"]
        return caddy(["run", "--adapter", "caddyfile", "--config", str(config)], mounts)

    def _wait(self) -> None:
        deadline = time.monotonic() + 30
        while True:
            try:
                self._greet()
                return
            except OSError:
                if self.process.poll() is not None or time.monotonic() > deadline:
                    text = (self.root / "caddy.log").read_text(encoding="utf-8")
                    self.close()
                    raise AssertionError(f"Caddy did not start:\n{text[-3000:]}") from None
                time.sleep(0.05)

    def _greet(self) -> None:
        """Fails with an `OSError` until Caddy answers and has its certificates."""
        ask(self.tunnel, "ready.invalid")
        if self.tls:
            site = f"ready.{self.base}"
            for listener, name in ((self.lan, self.app_host), (self.lan, site), (self.visitors, site)):
                Listener(listener.port, self.authorities / "local/root.crt").connect(name=name).close()

    def close(self) -> None:
        self.stop()
        self.log.close()
        for stub in (self.edge_lan, self.edge_tunnel, self.app):
            stub.close()
        shutil.rmtree(self.root, ignore_errors=True)

    # What `app` will do (part 2 of H-03): files first, then the file that switches the site on.

    def file(self, name: str, path: str, content: bytes = b"content", base: str | None = None) -> None:
        target = self.files / (base or self.base) / name / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)

    def site(self, name: str, kind: str, base: str | None = None) -> None:
        self.file(name, "index.html", f"<title>{name}</title>".encode(), base)
        routes = self.routes / (base or self.base)
        routes.mkdir(exist_ok=True)
        (routes / f"{name}.{kind}").touch()

    def received(self) -> list[Received]:
        return [*self.edge_lan.received, *self.edge_tunnel.received, *self.app.received]


def tags(html: bytes) -> Iterator[str]:
    """The names of the start tags of a page."""
    return iter(re.findall(r"<([a-z0-9]+)", html.decode("utf-8")))
