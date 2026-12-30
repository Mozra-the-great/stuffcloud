"""The real `edge` for the tests of this directory.

Standard library only. `STUFFCLOUD_EDGE` is the program (default: target/debug/stuffcloud-edge), or `STUFFCLOUD_EDGE_IMAGE` a
container image that has it (CI).
"""
from __future__ import annotations

import contextlib
import os
import pathlib
import re
import sqlite3
import subprocess
import tempfile
import time
import urllib.parse

from harness import BASE, CONNECTOR, REPO, Answer, Listener, ask, free_ports

SCHEMA = (REPO / "crates/edge-db/src/schema.sql").read_text(encoding="utf-8")
FORMAT = re.findall(r"pub const FORMAT: i32 = (\d+);", (REPO / "crates/edge-db/src/lib.rs").read_text(encoding="utf-8"))
# What the visitor types, and its Argon2id hash with 8 KiB of memory. A test in crates/edge/src/limits_tests.rs compares them.
WORD = "open sesame"
HASHED = (REPO / "tests/serving/password-hash.txt").read_text(encoding="ascii").strip()

# The group of `edge`, which is not the one of the app (#104). Without root it can only be one that whoever runs the tests is in.
GROUP = next((group for group in os.getgroups() if group != os.getgid()), os.getgid())

COOKIE = "__Host-stuffcloud-site"


def host(name: str) -> str:
    return f"{name}.{BASE}"


class Edge:
    """The process, with its file: in a directory of its own, or in the one that the real app writes to."""

    def __init__(self, directory: pathlib.Path | None = None) -> None:
        self.directory = directory or pathlib.Path(tempfile.mkdtemp(prefix="stuffcloud-edge-"))
        if directory is None:
            os.chown(self.directory, -1, GROUP)
            self.directory.chmod(0o750)
        # Where it notes which texts were read (ADR 0074).
        self.marks = pathlib.Path(tempfile.mkdtemp(prefix="stuffcloud-marks-"))
        os.chown(self.marks, -1, GROUP)
        self.marks.chmod(0o770)
        # Where it leaves the reports about sites (ADR 0082).
        self.reports = pathlib.Path(tempfile.mkdtemp(prefix="stuffcloud-reports-"))
        os.chown(self.reports, -1, GROUP)
        self.reports.chmod(0o770)
        self.lan, self.tunnel = free_ports(2)
        self.log = tempfile.TemporaryFile()  # noqa: SIM115

    def write(self, sites: dict[str, bool], version: bytes = b"v" * 16) -> None:
        """As `app` does: a whole new file, put in the place of the old one."""
        new = self.directory / "new"
        with contextlib.closing(sqlite3.connect(new)) as database, database:
            database.executescript(SCHEMA)
            database.execute(f"PRAGMA user_version = {int(FORMAT[0])}")
            rows = [(host(name), public, HASHED, version) for name, public in sites.items()]
            database.executemany("INSERT INTO protected_sites VALUES (?, ?, ?, ?, 0, NULL, 0)", rows)
            database.execute("INSERT INTO pass_keys (key, made_at) VALUES (?, 1)", (b"k" * 32,))
            database.execute("INSERT INTO file_mark VALUES (?)", (b"m" * 16,))
        new.replace(self.directory / "edge.sqlite3")

    def _command(self) -> tuple[list[str], dict[str, str]]:
        environment = {
            "STUFFCLOUD_EDGE_DIR": str(self.directory),
            "STUFFCLOUD_EDGE_MARKS_DIR": str(self.marks),
            "STUFFCLOUD_EDGE_REPORTS_DIR": str(self.reports),
            "STUFFCLOUD_EDGE_LAN_LISTEN": f"127.0.0.1:{self.lan}",
            "STUFFCLOUD_EDGE_TUNNEL_LISTEN": f"127.0.0.1:{self.tunnel}",
            "STUFFCLOUD_LOG_LEVEL": "debug",
        }
        image = os.environ.get("STUFFCLOUD_EDGE_IMAGE")
        if image is None:
            return [os.environ.get("STUFFCLOUD_EDGE", str(REPO / "target/debug/stuffcloud-edge")), "serve"], environment
        options = [part for name, value in environment.items() for part in ("--env", f"{name}={value}")]
        return [
            "docker", "run", "--rm", "--network", "host", "--user", f"65531:{GROUP}", "--read-only", "--cap-drop", "ALL",
            "--security-opt", "no-new-privileges:true", "--volume", f"{self.directory}:{self.directory}:ro",
            "--volume", f"{self.marks}:{self.marks}", "--volume", f"{self.reports}:{self.reports}", *options, image, "serve",
        ], {}

    def start(self) -> None:
        command, environment = self._command()
        self.process = subprocess.Popen(
            command, env={**os.environ, **environment}, stdin=subprocess.DEVNULL, stdout=self.log, stderr=subprocess.STDOUT,
        )
        deadline = time.monotonic() + 30
        while True:
            try:
                if ask(Listener(self.lan), "localhost", "/healthz").status == 204:
                    return
            except OSError:
                pass
            if self.process.poll() is not None or time.monotonic() > deadline:
                raise AssertionError(f"edge did not start:\n{self.said()[-3000:]}")
            time.sleep(0.05)

    def stop(self) -> None:
        self.process.terminate()
        self.process.wait(timeout=30)

    def said(self) -> str:
        self.log.seek(0)
        return self.log.read().decode("utf-8", "replace")


def view(listener: Listener, name: str, body: bytes = b"read=once", client: str = "192.0.2.1", **more: str) -> Answer:
    """What the form of a text that can be read once sends."""
    headers = {
        "Origin": f"https://{host(name)}", "Sec-Fetch-Site": "same-origin", "Content-Type": "application/x-www-form-urlencoded",
        "Cf-Connecting-Ip": client, **{key.replace("_", "-"): value for key, value in more.items()},
    }
    return ask(listener, host(name), "/.stuffcloud/view", "POST", headers, body, source=CONNECTOR)


def report(listener: Listener, name: str, body: bytes = b"reason=phishing&note=", client: str = "192.0.2.1", **more: str) -> Answer:
    """What the form to report a site sends."""
    headers = {
        "Origin": f"https://{host(name)}", "Sec-Fetch-Site": "same-origin", "Content-Type": "application/x-www-form-urlencoded",
        "Cf-Connecting-Ip": client, **{key.replace("_", "-"): value for key, value in more.items()},
    }
    return ask(listener, host(name), "/.stuffcloud/report", "POST", headers, body, source=CONNECTOR)


def unlock(listener: Listener, name: str, word: str = WORD, client: str = "192.0.2.1", **more: str) -> Answer:
    """What the form of a site sends."""
    headers = {
        "Origin": f"https://{host(name)}", "Sec-Fetch-Site": "same-origin", "Content-Type": "application/x-www-form-urlencoded",
        "Cf-Connecting-Ip": client, **{key.replace("_", "-"): value for key, value in more.items()},
    }
    body = urllib.parse.urlencode({"password": word}).encode()
    return ask(listener, host(name), "/.stuffcloud/unlock", "POST", headers, body, source=CONNECTOR)
