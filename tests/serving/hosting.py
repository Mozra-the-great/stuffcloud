"""The real app on the directories of the real Caddy of harness.py (#49).

Standard library only. `STUFFCLOUD_APP` is the program (default: the debug build of the repository), or
`STUFFCLOUD_APP_IMAGE` a container image that has it (CI: the image of the dev stack).
"""
from __future__ import annotations

import contextlib
import json
import os
import pathlib
import secrets
import sqlite3
import subprocess
import time
from collections.abc import Callable
from typing import Any

from edge import GROUP, Edge
from harness import APP_HOST, APP_ORIGIN, BASE, OUTER_PROXY, REPO, Answer, Stack, ask, free_ports

ZONE: dict[str, object] = {
    "sub_level": None, "enabled": True, "hosting_roles": ["user", "moderator", "admin"], "hosting_accounts": None,
    "anonymous_hosting": False, "public_sites": True, "reserved_names": [], "interstitial": False, "dns_provider": None,
}
# The scheduler looks once a minute (`site_work::INTERVAL`); the rest is for a slow machine.
TICK = 60.0
SLACK = 20.0
# Files that a visitor may still be reading rest for some seconds (`DEFAULT_GRACE` of the store); the next look after that deletes them.
GONE = 2 * TICK + SLACK


def until(what: str, reached: Callable[[], bool], seconds: float) -> None:
    deadline = time.monotonic() + seconds
    while not reached():
        if time.monotonic() > deadline:
            raise AssertionError(f"not within {seconds:.0f} seconds: {what}")
        time.sleep(0.1)


class App:
    """The app behind the LAN listener of a `Stack`. Caddy is the only way to it, as in a deployment."""

    def __init__(self, edge: Edge | None = None) -> None:
        port = free_ports(1)[0]
        self.stack = Stack(app_port=port, edge_ports=(edge.lan, edge.tunnel) if edge else None)
        self.data = self.stack.root / "app"
        self.data.mkdir()
        self.environment = {
            "STUFFCLOUD_APP_URL": APP_ORIGIN,
            "STUFFCLOUD_LISTEN": f"127.0.0.1:{port}",
            "STUFFCLOUD_DATA_DIR": str(self.data),
            "STUFFCLOUD_SITES_DIR": str(self.stack.files),
            "STUFFCLOUD_ROUTES_DIR": str(self.stack.routes),
            "STUFFCLOUD_TRUSTED_PROXIES": f"127.0.0.1,{OUTER_PROXY}",
        }
        self.directories = [self.data, self.stack.files, self.stack.routes]
        if edge:
            self.environment["STUFFCLOUD_EDGE_DIR"] = str(edge.directory)
            self.environment["STUFFCLOUD_EDGE_MARKS_DIR"] = str(edge.marks)
            self.environment["STUFFCLOUD_EDGE_REPORTS_DIR"] = str(edge.reports)
            self.directories += [edge.directory, edge.marks, edge.reports]
        self.log = (self.stack.root / "app.log").open("wb")
        try:
            # The first start makes the database.
            self.start()
            self.host("zone", "put", BASE, document=ZONE)
            self.host("settings", "put", "signup", document={"mode": "open"})
        except BaseException:
            self.close()
            raise

    def _command(self, *arguments: str, name: str = "") -> list[str]:
        image = os.environ.get("STUFFCLOUD_APP_IMAGE")
        if image is None:
            return [os.environ.get("STUFFCLOUD_APP", str(REPO / "target/debug/stuffcloud-app")), *arguments]
        options = [part for path in self.directories for part in ("--volume", f"{path}:{path}")]
        options += [part for key, value in self.environment.items() for part in ("--env", f"{key}={value}")]
        if name:
            options += ["--name", name]
        return [
            "docker", "run", "--rm", "--interactive", "--network", "host", "--user", f"{os.getuid()}:{os.getgid()}", "--group-add", str(GROUP),
            "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges:true", *options, image, *arguments,
        ]

    def host(self, *arguments: str, document: object = None) -> Any:
        """A command of the operator on the machine."""
        given = b"" if document is None else json.dumps(document).encode()
        done = subprocess.run(
            self._command(*arguments), env={**os.environ, **self.environment}, input=given, capture_output=True, check=False, timeout=60,
        )
        if done.returncode != 0:
            raise AssertionError(f"{arguments}: {done.stderr.decode('utf-8', 'replace')[-2000:]}")
        return json.loads(done.stdout)

    def start(self) -> None:
        # A name of its own for each start, because the one before may still be on its way out.
        self.container = f"stuffcloud-serving-{secrets.token_hex(6)}"
        self.process = subprocess.Popen(
            self._command("serve", name=self.container), env={**os.environ, **self.environment}, stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT,
        )

        def ready() -> bool:
            if self.process.poll() is not None:
                text = (self.stack.root / "app.log").read_text(encoding="utf-8", errors="replace")
                raise AssertionError(f"the app ended:\n{text[-3000:]}")
            return ask(self.stack.lan, APP_HOST, "/api/v1/features").status == 200

        until("the app answers", ready, 60)

    def stop(self) -> None:
        self.process.terminate()
        self.process.wait(timeout=60)

    def kill(self) -> None:
        """Ends the process as a crash does."""
        if "STUFFCLOUD_APP_IMAGE" in os.environ:
            # `self.process` is only the client of Docker: without it the container goes on.
            subprocess.run(["docker", "kill", self.container], check=True, capture_output=True, timeout=60)
        else:
            self.process.kill()
        self.process.wait(timeout=60)
        # Otherwise the next start would find the old process and take it for the new one.
        until("the app is gone", lambda: ask(self.stack.lan, APP_HOST, "/api/v1/features").status == 502, 30)

    def close(self) -> None:
        if self.process.poll() is None:
            self.stop()
        self.log.close()
        self.stack.close()

    def end_now(self, name: str) -> None:
        """Moves the end of a site to this moment: the shortest lifetime is too long for a test."""
        now = time.time_ns() // 1_000_000
        with contextlib.closing(sqlite3.connect(self.data / "stuffcloud.sqlite3", timeout=30)) as database, database:
            changed = database.execute("UPDATE sites SET expires_at = ? WHERE name = ? AND state = 'published'", (now, name))
            if changed.rowcount != 1:
                raise AssertionError(f"{changed.rowcount} sites are called {name}")

    def files_with(self, content: bytes) -> list[pathlib.Path]:
        """Every file below the directory of the sites that has `content` in it, also those that nobody serves."""
        found = []
        for path in self.stack.files.rglob("*"):
            # A file can go while this looks.
            with contextlib.suppress(FileNotFoundError):
                if path.is_file() and content in path.read_bytes():
                    found.append(path)
        return found


class Person:
    """Somebody with an account, in a browser."""

    def __init__(self, app: App, login: str) -> None:
        self.app, self.login = app, login
        self.cookies: dict[str, str] = {}
        self.refresh()
        document = {"login": login, "email": f"{login}@example.com", "password": secrets.token_urlsafe(24)}
        self.expect(201, "POST", "/auth/register", document)
        self.refresh()

    def refresh(self) -> None:
        self.token = ""
        self.token = self.expect(200, "GET", "/auth/session")["csrf_token"]

    def call(self, method: str, path: str, document: object = None, content: bytes | None = None, etag: str = "", kind: str = "application/octet-stream") -> Answer:
        headers = {"Origin": APP_ORIGIN, "X-CSRF-Token": self.token}
        headers["Cookie"] = "; ".join(f"{name}={value}" for name, value in self.cookies.items())
        if etag:
            headers["If-Match"] = etag
        body = content or b""
        if document is not None:
            body = json.dumps(document).encode()
        headers["Content-Type"] = kind if document is None else "application/json"
        answer = ask(self.app.stack.lan, APP_HOST, f"/api/v1{path}", method, headers, body)
        for name, value in answer.headers:
            if name.lower() == "set-cookie":
                cookie, _, text = value.split(";")[0].partition("=")
                self.cookies[cookie] = text
        return answer

    def expect(self, status: int, method: str, path: str, document: object = None, content: bytes | None = None, etag: str = "") -> Any:
        answer = self.call(method, path, document, content, etag)
        if answer.status != status:
            raise AssertionError(f"{method} {path}: {answer.status} {answer.body[:500]!r}")
        return json.loads(answer.body) if answer.body else None

    def upload(self, name: str, page: bytes) -> str:
        """Starts a version of a site with one page. Gives the path of the version."""
        started = self.expect(201, "POST", f"/sites/{BASE}/{name}/versions")
        version = f"/sites/{BASE}/{name}/versions/{started['resource']['meta']['version']['id']}"
        self.expect(201, "PUT", f"{version}/files/index.html", content=page)
        return version

    def publish(self, name: str, page: bytes, visibility: str = "public") -> None:
        self.expect(201, "PUT", f"/sites/{BASE}/{name}", {"visibility": visibility})
        self.expect(200, "POST", f"{self.upload(name, page)}/publish", {"lifetime": "1h"})

    def delete_account(self) -> None:
        etag = self.expect(200, "DELETE", "/account?dry_run=true")["etag"]
        self.expect(200, "DELETE", "/account", etag=etag)
